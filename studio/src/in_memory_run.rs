//! Native Studio owner of an admitted effect-free Runtime V1 visit.
use super::*;
use crate::catalog::Msg;
use gpui::Modifiers;
use lensweft_editor::{Scalar, Scope};
use lensweft_runtime::{
    run_control::{RunIdentity, StopProgress},
    runtime_v1::{self, Host, Phase, Request, RunKey, RunReport, StepUpdate, Value},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    num::NonZeroU64,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[path = "run_summary.rs"]
pub(super) mod run_summary;

#[path = "run_dock_tools.rs"]
mod tools;

#[path = "run_files.rs"]
pub(super) mod files;

#[path = "run_pause.rs"]
mod pause;

#[path = "in_memory_run_observer.rs"]
mod observer;

#[path = "in_memory_run_entry.rs"]
mod entry;

#[path = "in_memory_run_field_check.rs"]
mod field_check;
pub(super) use field_check::{RecheckNotice, RepairOrigin};

struct DockNavigation {
    order: Vec<FocusHandle>,
    additional_focus: Vec<FocusHandle>,
    /// Focusable children of a scrolled view, by child index.
    rows: Option<(ScrollHandle, Vec<(usize, FocusHandle)>)>,
    /// Controls at any depth of a scrolled view, by painted place.
    placed: Option<(ScrollHandle, Vec<run_results::Placed>)>,
}

impl DockNavigation {
    fn new(order: Vec<FocusHandle>) -> Self {
        Self {
            order,
            additional_focus: Vec::new(),
            rows: None,
            placed: None,
        }
    }
}

struct RunInput {
    id: Id,
    name: String,
    ty: Scalar,
    field: Entity<TextInput>,
    _watch: gpui::Subscription,
}

impl RunInput {
    fn kind(&self) -> &'static str {
        match self.ty {
            Scalar::Text => "Text",
            Scalar::Boolean => "Boolean",
            Scalar::Integer => "Integer",
            Scalar::Date => "Date",
            _ => unreachable!("unsupported declaration"),
        }
    }

    fn parse(&self, c: &App) -> Result<Value, Msg> {
        let raw = self.field.read(c).value();
        match self.ty {
            Scalar::Text if raw.len() <= lensweft_runtime::portable_text::MAX_TEXT_BYTES => {
                Ok(Value::Text(raw.into()))
            }
            Scalar::Text => Err(Msg::Source(
                "Use at most 8192 UTF-8 bytes.",
                "Nhập tối đa 8192 byte UTF-8.",
            )),
            Scalar::Boolean => raw
                .parse()
                .map(Value::Boolean)
                .map_err(|_| Msg::Source("Enter true or false.", "Nhập true hoặc false.")),
            Scalar::Integer => raw.parse().map(Value::Integer).map_err(|_| {
                Msg::Source(
                    "Enter a signed 64-bit integer.",
                    "Nhập số nguyên 64 bit có dấu.",
                )
            }),
            Scalar::Date => lensweft_editor::Date::from_wire(raw)
                .map(Value::Date)
                .ok_or(Msg::Source(
                    "Enter a valid date in YYYY-MM-DD.",
                    "Nhập ngày hợp lệ theo dạng YYYY-MM-DD.",
                )),
            _ => Err(Msg::BindingUnavailable),
        }
    }
}

pub(super) struct Panel {
    pin: DraftPin,
    origin: FocusHandle,
    launch: FocusHandle,
    stop: FocusHandle,
    back: FocusHandle,
    controls: run_results::Controls,
    tools: tools::Tools,
    setup_scroll: ScrollHandle,
    setup_history_focus: FocusHandle,
    dock_toggle: FocusHandle,
    dock_chip: FocusHandle,
    reveal_observation: FocusHandle,
    observe: FocusHandle,
    observing: bool,
    run_again: FocusHandle,
    collapsed: bool,
    forced_compact: bool,
    dock_return: Option<FocusHandle>,
    inputs: Vec<RunInput>,
    files: files::Files,
    validate_inputs: bool,
    unsupported_inputs: bool,
    authored_check: Option<field_check::Finding>,
    #[cfg(test)]
    hold_terminal_delivery: Rc<std::cell::Cell<bool>>,
    #[cfg(test)]
    observation_batch_limit: Rc<std::cell::Cell<usize>>,
    #[cfg(test)]
    worker_pause: Rc<RefCell<Option<observer::WorkerPause>>>,
    active: Option<Active>,
}

/// Single presentation projection of the current RunVisit. No inferred
/// progress, terminal outcome, or authority is created by the Designer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExecutionStatus {
    Setup,
    UnsupportedInputs,
    FieldRepair,
    Checking,
    Running,
    Waiting,
    AwaitingReport,
    Stopping,
    Disconnected,
    Succeeded,
    Withheld,
    Rejected,
    BusinessException,
    Failed,
    Stopped,
    Cancelled,
    TimedOut,
}

impl ExecutionStatus {
    pub(super) fn label(self, locale: Locale) -> &'static str {
        let (en, vi) = match self {
            Self::Setup => ("Run setup", "Thiết lập lượt chạy"),
            Self::UnsupportedInputs => ("Check input declarations", "Kiểm tra khai báo đầu vào"),
            Self::FieldRepair => ("Can’t run yet", "Chưa thể chạy"),
            Self::Checking => ("Checking…", "Đang kiểm tra…"),
            Self::Running => ("Running", "Đang chạy"),
            Self::Waiting => ("Waiting", "Đang chờ"),
            Self::AwaitingReport => ("Waiting for final report", "Đang chờ kết quả cuối"),
            Self::Stopping => ("Stopping…", "Đang dừng…"),
            Self::Disconnected => ("No final report received", "Chưa nhận kết quả cuối"),
            Self::Succeeded => ("Run succeeded", "Chạy thành công"),
            Self::Withheld => (
                "Run report received; values withheld",
                "Đã nhận kết quả; không hiển thị giá trị",
            ),
            Self::Rejected => ("Run refused before step 1", "Bị từ chối trước bước 1"),
            Self::BusinessException => {
                ("Ended: business exception", "Kết thúc: ngoại lệ nghiệp vụ")
            }
            Self::Failed => ("Run failed", "Chạy thất bại"),
            Self::Stopped => ("Run stopped", "Đã dừng"),
            Self::Cancelled => ("Run cancelled", "Đã hủy"),
            Self::TimedOut => ("Run timed out", "Hết thời gian"),
        };
        locale.label(Msg::Source(en, vi))
    }
    pub(super) fn tone(self, theme: Theme) -> u32 {
        match self {
            Self::Succeeded => theme.success,
            Self::Failed | Self::Rejected | Self::TimedOut => theme.danger,
            Self::UnsupportedInputs
            | Self::FieldRepair
            | Self::Stopping
            | Self::Disconnected
            | Self::BusinessException
            | Self::Withheld => theme.warning,
            Self::Checking | Self::Running | Self::Waiting | Self::AwaitingReport => theme.accent,
            Self::Setup | Self::Stopped | Self::Cancelled => theme.muted,
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Succeeded => Icon::Check,
            Self::Failed | Self::Rejected | Self::TimedOut => Icon::Close,
            Self::UnsupportedInputs
            | Self::FieldRepair
            | Self::Stopping
            | Self::Disconnected
            | Self::BusinessException
            | Self::Withheld => Icon::Warning,
            Self::Stopped | Self::Cancelled => Icon::Stop,
            Self::Setup => Icon::Start,
            Self::Checking | Self::Running | Self::Waiting | Self::AwaitingReport => Icon::Clock,
        }
    }
    /// What the outcome means for the user. Only facts Runtime V1 or Studio
    /// already established; the failure line itself stays in the report body.
    fn detail(self, locale: Locale) -> Option<&'static str> {
        let (en, vi) = match self {
            Self::Succeeded => ("The results are below.", "Kết quả ở bên dưới."),
            Self::Rejected => (
                "This version cannot run the draft as it is. No step ran.",
                "Phiên bản này chưa chạy được bản nháp hiện tại. Chưa bước nào chạy.",
            ),
            Self::BusinessException => (
                "The workflow ended itself with this reason. There are no results.",
                "Quy trình tự kết thúc với lý do này. Không có kết quả.",
            ),
            Self::Failed => (
                "A step started and could not finish. There are no results.",
                "Một bước đã bắt đầu nhưng không hoàn tất. Không có kết quả.",
            ),
            Self::Stopped | Self::Cancelled | Self::TimedOut => {
                ("There are no results.", "Không có kết quả.")
            }
            Self::Stopping => (
                "Stop requested. A request is not yet a result.",
                "Đã yêu cầu dừng. Yêu cầu chưa phải là kết quả.",
            ),
            Self::Checking | Self::Running | Self::Waiting | Self::AwaitingReport => (
                "Editing waits until this run finishes or you stop it.",
                "Hãy chờ lượt chạy xong hoặc dừng nó rồi mới sửa.",
            ),
            Self::Setup => (
                "Values stay in this run. The draft does not change.",
                "Giá trị chỉ dùng trong lượt chạy này. Bản nháp không đổi.",
            ),
            Self::UnsupportedInputs | Self::FieldRepair | Self::Disconnected | Self::Withheld => {
                return None;
            }
        };
        Some(locale.label(Msg::Source(en, vi)))
    }
    pub(super) fn mark(self) -> &'static str {
        match self {
            Self::Succeeded => "✓",
            Self::Failed | Self::Rejected | Self::TimedOut => "×",
            Self::UnsupportedInputs
            | Self::FieldRepair
            | Self::Stopping
            | Self::Disconnected
            | Self::BusinessException
            | Self::Withheld => "!",
            Self::Stopped | Self::Cancelled => "■",
            _ => "●",
        }
    }
}

impl Panel {
    #[cfg(test)]
    pub(super) fn report(&self) -> Option<&RunReport> {
        self.active.as_ref()?.report.as_deref()
    }

    pub(super) fn execution_status(&self, studio: &Studio) -> Option<ExecutionStatus> {
        use ExecutionStatus::*;
        if !self.current(studio) {
            return None;
        }
        let Some(active) = &self.active else {
            return Some(if self.authored_check.is_some() {
                FieldRepair
            } else if self.unsupported_inputs {
                UnsupportedInputs
            } else {
                Setup
            });
        };
        Some(if let Some(report) = &active.report {
            match report.terminal {
                runtime_v1::Terminal::Succeeded if active.requested_stop => Withheld,
                runtime_v1::Terminal::Succeeded => Succeeded,
                runtime_v1::Terminal::Rejected(_) => Rejected,
                runtime_v1::Terminal::Failed(runtime_v1::Failure::BusinessException) => {
                    BusinessException
                }
                runtime_v1::Terminal::Failed(_) => Failed,
                runtime_v1::Terminal::Stopped => Stopped,
                runtime_v1::Terminal::Cancelled => Cancelled,
                runtime_v1::Terminal::TimedOut => TimedOut,
            }
        } else if active.disconnected {
            Disconnected
        } else if active.requested_stop {
            Stopping
        } else if active.waiting.is_some() {
            Waiting
        } else if active.latest().is_some_and(|u| {
            matches!(
                u.event.phase,
                Phase::Started | Phase::Iteration { .. } | Phase::Attempt { .. }
            )
        }) {
            Running
        } else if active.latest().is_some() {
            AwaitingReport
        } else {
            Checking
        })
    }
    pub(super) fn current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
    }

    /// While running, a loop that has not reached an item yet has no number of
    /// its own; its card must not show the number of the loop around it.
    pub(super) fn loop_reported(&self, node: &Id) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.report.is_some() || active.loops.has(node))
    }

    pub(super) fn loop_progress(&self, studio: &Studio, node: &Id) -> Option<String> {
        let active = self.active.as_ref().filter(|_| self.current(studio))?;
        if let Some(summary) = active.report.as_ref().and(active.summary.as_ref()) {
            return summary.progress(node);
        }
        if active.disconnected {
            return None;
        }
        let loops = loop_progress::loops_around(studio.document.editable()?, node);
        loop_progress::text(&active.loops.of(&loops), studio.locale)
    }

    fn compact(&self, window: &Window) -> bool {
        self.collapsed || !Self::can_expand(window)
    }

    fn can_expand(window: &Window) -> bool {
        f32::from(window_frame::screen_size(window).height) >= 292.
    }

    fn report_ready(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.report.is_some())
    }

    fn compact_back(&self) -> FocusHandle {
        if self.report_ready() {
            self.controls.back.clone()
        } else {
            self.back.clone()
        }
    }

    fn expanded_default_focus(&self, c: &App) -> FocusHandle {
        if self.report_ready() {
            self.controls.reading.clone()
        } else if let Some(active) = &self.active {
            if active.requested_stop || active.disconnected {
                self.back.clone()
            } else {
                self.stop.clone()
            }
        } else {
            self.inputs
                .first()
                .map(|input| input.field.focus_handle(c))
                .or_else(|| self.files.first_focus())
                .unwrap_or_else(|| {
                    if self.unsupported_inputs {
                        self.back.clone()
                    } else {
                        self.launch.clone()
                    }
                })
        }
    }
}

struct Active {
    visit: in_memory_run_visit::RunVisit,
    receipt: in_memory_run_visit::Receipt,
    workflow: Id,
    revision: u64,
    identity: RunIdentity,
    /// The newest received step events, oldest first.
    observed: VecDeque<StepUpdate>,
    /// The bounded channel dropped at least one event before a received one.
    missed_events: bool,
    loops: loop_progress::Position,
    /// Written by the worker, so a full inbox cannot lose a wait.
    pause: pause::Pause,
    /// The wait on screen and its whole seconds left.
    waiting: Option<(Id, u64)>,
    sent_inputs: Vec<run_results::SentInput>,
    entry: entry::Entry,
    /// The setup asked for nothing, so Run again starts at once.
    direct: bool,
    summary: Option<run_summary::Summary>,
    requested_stop: bool,
    disconnected: bool,
    report: Option<Arc<RunReport>>,
    /// When the report came and Run took the place of Stop on the bar.
    ended: Option<Instant>,
}

impl Active {
    fn latest(&self) -> Option<&StepUpdate> {
        self.observed.back()
    }
}

/// One truthful mark from the latest admitted observation only. The live
/// event channel can be lossy, so do not infer other nodes' state or timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NodeObservationMark(pub(super) Phase);

impl NodeObservationMark {
    pub(super) fn label(self, locale: Locale) -> &'static str {
        let (en, vi) = match self.0 {
            Phase::Started => ("Latest: step started", "Mới nhất: bước bắt đầu"),
            Phase::Completed => ("Latest: step completed", "Mới nhất: bước hoàn tất"),
            Phase::Iteration { .. } | Phase::Selected(lensweft_editor::Branch::Body) => {
                ("Loop iteration", "Lượt lặp")
            }
            Phase::Attempt { .. } | Phase::Selected(lensweft_editor::Branch::Try) => {
                ("Latest: a new attempt", "Mới nhất: một lần thử mới")
            }
            Phase::Selected(lensweft_editor::Branch::Catch) => (
                "Latest: went on after an error",
                "Mới nhất: đã đi tiếp sau lỗi",
            ),
            Phase::Selected(lensweft_editor::Branch::Then) => {
                ("Latest: took the Yes branch", "Mới nhất: đã chọn nhánh Thì")
            }
            Phase::Selected(lensweft_editor::Branch::Else) => {
                ("Latest: took the No branch", "Mới nhất: đã chọn nhánh Khác")
            }
        };
        locale.label(Msg::Source(en, vi))
    }
    pub(super) fn glyph(self, theme: Theme) -> (Icon, u32) {
        match self.0 {
            Phase::Completed => (Icon::Check, theme.success),
            Phase::Started => (Icon::Start, theme.accent),
            Phase::Iteration { .. } | Phase::Attempt { .. } | Phase::Selected(_) => {
                (Icon::Right, theme.accent)
            }
        }
    }
}

/// Explicit navigation receipt from one actual, already admitted observation.
/// No change to selection, workflow, zoom, execution or output publication.
#[derive(Clone)]
struct LiveReveal {
    identity: RunIdentity,
    ordinal: usize,
    node: Id,
    view: View,
    focus: FocusHandle,
}

/// Longer than a double click and the reaction to a button that changed.
const RUN_AFTER_STOP: Duration = Duration::from_millis(700);
pub(super) const EXECUTION_SLOT_WIDTH: f32 = 96.;

/// Every variable that a step in here reads.
pub(super) fn referenced(nodes: &[Node]) -> std::collections::HashSet<Id> {
    let mut references = std::collections::HashSet::new();
    let mut pending: Vec<_> = nodes.iter().collect();
    while let Some(node) = pending.pop() {
        match node {
            lensweft_editor::Node::Action {
                action: Action::Catalog(action),
                ..
            } => {
                for value in action.bindings().inputs.values() {
                    if let lensweft_editor::Input::Variable(id) = value {
                        references.insert(id.clone());
                    }
                }
                let rules = action.rule_variables().into_iter();
                references.extend(rules.map(|(id, _)| id));
            }
            Node::IfV2 { condition, .. } => {
                references.extend(condition.variables().into_iter().cloned());
            }
            Node::ForEach { items, .. } => {
                references.insert(items.clone());
            }
            _ => {}
        }
        pending.extend(node.arms().flat_map(|(_, nodes)| nodes));
    }
    references
}

impl Studio {
    pub(super) fn toolbar_stop_available(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            panel.current(self)
                && panel.active.as_ref().is_some_and(|active| {
                    active.report.is_none() && !active.requested_stop && !active.disconnected
                })
        })
    }

    fn invoke_toolbar_stop(
        &mut self,
        identity: RunIdentity,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.runtime_run_trigger.is_rendered(w)
            || !self.toolbar_stop_available()
            || !self.in_memory.as_ref().is_some_and(|panel| {
                &panel.stop == painted
                    && panel
                        .active
                        .as_ref()
                        .is_some_and(|a| a.identity == identity)
            })
        {
            return;
        }
        // Same canonical guarded RunVisit request_stop as the dock Stop.
        // No second signal, execution authority or outcome is created.
        self.stop_in_memory(w, c);
    }

    pub(super) fn toolbar_stop_control(
        &self,
        height: f32,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.in_memory.as_ref()?;
        if !panel.current(self) {
            return None;
        }
        let active = panel.active.as_ref()?;
        if active.report.is_some() || active.disconnected {
            return None;
        }
        if active.requested_stop {
            let label = ExecutionStatus::Stopping.label(self.locale);
            return Some(
                div()
                    .id("runtime-v1-toolbar-stopping")
                    .debug_selector(|| "runtime-v1-toolbar-stopping".into())
                    .role(Role::Status)
                    .aria_label(label)
                    .h(px(height))
                    .w(px(EXECUTION_SLOT_WIDTH))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(theme.selection))
                    .text_color(rgb(theme.muted))
                    .child(label)
                    .into_any_element(),
            );
        }
        let label = self.locale.label(Msg::Source("Stop", "Dừng"));
        let title = self
            .locale
            .label(Msg::Source("Stop · Shift+F5", "Dừng · Shift+F5"));
        let identity = active.identity;
        let painted = panel.stop.clone();
        let keyboard = painted.clone();
        Some(
            button(
                theme,
                format!("runtime-toolbar-stop-{}", identity.run.get()),
            )
            .debug_selector(|| "runtime-v1-toolbar-stop".into())
            .track_focus(&self.runtime_run_trigger)
            .key_context("ActivateChoice")
            .aria_label(label)
            .aria_keyshortcuts("Shift+F5")
            .tooltip(super::commands::tip(theme, title))
            .h(px(height))
            .w(px(EXECUTION_SLOT_WIDTH))
            .flex_none()
            .justify_center()
            .border_1()
            .border_color(rgb(theme.danger))
            .text_color(rgb(theme.danger))
            .child(Icon::Stop.glyph(theme.danger))
            .child(label)
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, _, w, c| s.invoke_toolbar_stop(identity, &painted, w, c)))
            .on_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                if !event.is_held
                    && ((event.keystroke.modifiers == Modifiers::default()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space"))
                        || (event.keystroke.modifiers == Modifiers::shift()
                            && event.keystroke.key == "f5"))
                {
                    s.invoke_toolbar_stop(identity, &keyboard, w, c);
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .into_any_element(),
        )
    }

    /// Run keeps its place on the bar through a visit. It starts what Run setup
    /// shows, or runs the draft again once there is a report. Without one it is
    /// not known what the run did, so the person closes that visit first.
    pub(super) fn bar_run_ready(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            panel.current(self)
                && match &panel.active {
                    Some(active) => active.report.is_some(),
                    None => panel.authored_check.is_none() && !panel.unsupported_inputs,
                }
        })
    }

    pub(super) fn run_from_bar(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !w.is_window_active()
            || !self.runtime_run_trigger.is_rendered(w)
            || !self.bar_run_ready()
            || self.stop_was_just_here(c)
        {
            return;
        }
        if self.in_memory.as_ref().is_some_and(|p| p.active.is_none()) {
            self.start_in_memory(w, c);
        } else {
            self.close_in_memory(w, c);
            self.run_in_memory(None, w, c);
        }
    }

    /// Run and Stop share one place. A press meant for Stop, or the second half
    /// of a double click on it, can come just after the run ended by itself.
    fn stop_was_just_here(&self, c: &Context<Self>) -> bool {
        self.in_memory
            .as_ref()
            .and_then(|panel| panel.active.as_ref()?.ended)
            .is_some_and(|ended| {
                c.background_executor().now().duration_since(ended) < RUN_AFTER_STOP
            })
    }

    fn toolbar_can_expand_dock(&self) -> bool {
        self.in_memory
            .as_ref()
            .is_some_and(|p| p.current(self) && p.collapsed && !p.forced_compact)
    }

    fn activate_run_status_chip(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active() || !Panel::can_expand(w) || !painted.is_rendered(w) {
            return;
        }
        let Some(toggle) = self
            .in_memory
            .as_ref()
            .filter(|p| {
                p.current(self) && p.dock_chip == *painted && p.collapsed && !p.forced_compact
            })
            .map(|p| p.dock_toggle.clone())
        else {
            return;
        };
        // Reuse the exact existing compact Expand control's canonical
        // transition and focus restoration. No new Run or report lifecycle.
        self.toggle_in_memory_dock(&toggle, true, w, c);
    }

    /// One status source, actionable only when this exact dock is collapsed
    /// and physically expandable. Wide text/compact symbol keep full AX.
    pub(super) fn toolbar_runtime_chip(
        &self,
        wide: bool,
        height: f32,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<(AnyElement, f32, bool)> {
        let p = self.in_memory.as_ref()?;
        let phase = p.execution_status(self)?;
        let title = phase.label(self.locale);
        let width = if wide { 176. } else { 36. };
        // R4 status is one bounded chip. At compact width the glyph is
        // retained, but the exact localized phase remains in its AX name
        // and tooltip rather than competing with the primary Run/Stop.
        let contents = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w_0()
                .gap(px(6.))
                .child(div().flex_none().child(phase.mark()))
                .when(wide, |row| {
                    row.child(
                        div()
                            .debug_selector(|| "designer-runtime-caption".into())
                            .text_color(rgb(theme.muted))
                            .min_w_0()
                            .truncate()
                            .child(title),
                    )
                })
        };
        if self.toolbar_can_expand_dock() {
            let action = self
                .locale
                .label(Msg::Source("Show Run dock", "Mở vùng Chạy"));
            let name = format!("{action} · {title}");
            let click = p.dock_chip.clone();
            let key = click.clone();
            Some((
                button(theme, (ElementId::from(&click), "designer-runtime-open"))
                    .debug_selector(|| "designer-runtime-open".into())
                    .track_focus(&p.dock_chip)
                    .aria_label(name.clone())
                    .aria_keyshortcuts("Control+J")
                    .tooltip(super::commands::tip(theme, &name))
                    .h(px(height))
                    .w(px(width))
                    .flex_none()
                    .justify_center()
                    .when(wide, |d| d.justify_end().px_2())
                    .text_color(rgb(phase.tone(theme)))
                    .child(contents())
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(
                        c.listener(move |s, _, w, c| s.activate_run_status_chip(&click, w, c)),
                    )
                    .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                        if !e.is_held
                            && e.keystroke.modifiers == Modifiers::default()
                            && matches!(e.keystroke.key.as_str(), "enter" | "space")
                        {
                            s.activate_run_status_chip(&key, w, c);
                            w.prevent_default();
                            c.stop_propagation();
                        }
                    }))
                    .into_any_element(),
                width,
                true,
            ))
        } else {
            Some((
                div()
                    .id("designer-runtime-status")
                    .debug_selector(|| "designer-runtime-status".into())
                    .role(Role::Status)
                    .aria_label(title)
                    .text_color(rgb(phase.tone(theme)))
                    .flex_none()
                    .w(px(width))
                    .h(px(height))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(wide, |d| d.justify_end().px_2())
                    .tooltip(super::commands::tip(theme, title))
                    .child(contents())
                    .into_any_element(),
                width,
                false,
            ))
        }
    }

    fn live_reveal_receipt(&self, panel: &Panel) -> Option<LiveReveal> {
        if !panel.current(self) {
            return None;
        }
        let active = panel.active.as_ref()?;
        if active.report.is_some() || active.disconnected {
            return None;
        }
        let event = active.latest()?;
        let draft = self.document.editable()?;
        // The incumbent sequence lookup handles nested authored nodes. No
        // synthetic target or cross-document selection is manufactured.
        draft.sequence_edge(&event.event.node, false)?;
        Some(LiveReveal {
            identity: active.identity,
            ordinal: event.ordinal,
            node: event.event.node.clone(),
            view: draft.view,
            focus: panel.reveal_observation.clone(),
        })
    }

    fn reveal_live_observation(
        &mut self,
        painted: &LiveReveal,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active() || !painted.focus.is_rendered(w) {
            return;
        }
        let Some(current) = self
            .in_memory
            .as_ref()
            .and_then(|p| self.live_reveal_receipt(p))
        else {
            return;
        };
        if current.identity != painted.identity
            || current.ordinal != painted.ordinal
            || current.node != painted.node
            || current.view != painted.view
            || current.focus != painted.focus
        {
            return;
        }
        let bounds = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", current.node.as_str()))
            .filter(|control| {
                control.drawn
                    && control.node.as_ref() == Some(&current.node)
                    && control.focus.is_rendered(w)
            })
            .map(|control| control.bounds.get());
        let Some(bounds) = bounds.filter(|b| !b.is_empty()) else {
            return;
        };
        let aperture = self.clear_view();
        if aperture.is_empty()
            || [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                .iter()
                .any(|v| !f32::from(*v).is_finite())
        {
            return;
        }
        // Don't steal the user's pan when the exact node is already visible.
        // Existing canonical reveal adjusts only the actual scroll aperture.
        if bounds.left() < aperture.left()
            || bounds.right() > aperture.right()
            || bounds.top() < aperture.top()
            || bounds.bottom() > aperture.bottom()
        {
            self.reveal(bounds, w);
            c.notify();
        }
    }

    fn live_reveal_control(
        &self,
        panel: &Panel,
        wide: bool,
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let painted = self.live_reveal_receipt(panel)?;
        let click = painted.clone();
        let key = painted.clone();
        let name = self
            .locale
            .label(Msg::Source("Show the latest step", "Hiện bước mới nhất"));
        let caption = self.locale.label(Msg::Source("Show step", "Hiện bước"));
        Some(
            button(
                theme,
                (
                    ElementId::from(&painted.focus),
                    "runtime-v1-reveal-observed",
                ),
            )
            .debug_selector(|| "runtime-v1-reveal-observed".into())
            .track_focus(&painted.focus)
            .aria_label(name)
            .tooltip(super::commands::tip(theme, name))
            .when(!wide, |d| d.w(px(metrics::BUTTON)).justify_center())
            .when(wide, |d| d.px_2().child(caption))
            .child(Icon::Canvas.glyph(theme.accent))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, _, w, c| s.reveal_live_observation(&click, w, c)))
            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                if !e.is_held
                    && key.focus.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    s.reveal_live_observation(&key, w, c);
                    w.prevent_default();
                    c.stop_propagation();
                }
            })),
        )
    }

    pub(super) fn run_terminal_mark(&self, node: &Id) -> Option<run_summary::TerminalMark> {
        self.ended_run()?.terminal_mark(node)
    }

    /// The branch that a condition took in the run that is over.
    pub(super) fn run_taken_branch(&self, node: &Id) -> Option<lensweft_editor::Branch> {
        self.ended_run()?.taken(node)
    }

    fn ended_run(&self) -> Option<&run_summary::Summary> {
        let panel = self.in_memory.as_ref()?;
        if !panel.current(self) {
            return None;
        }
        let active = panel.active.as_ref()?;
        active.report.as_ref()?;
        active.summary.as_ref()
    }

    pub(super) fn run_observation_mark(&self, node: &Id) -> Option<NodeObservationMark> {
        let panel = self.in_memory.as_ref()?;
        if !panel.current(self) {
            return None;
        }
        let active = panel.active.as_ref()?;
        if active.report.is_some() || active.disconnected {
            return None;
        }
        let observed = active.latest()?;
        (observed.event.node == *node).then_some(NodeObservationMark(observed.event.phase))
    }

    pub(super) fn can_open_in_memory(&self, c: &App) -> bool {
        self.in_memory.is_none()
            && !self.blocked(c)
            && self.document.editable().is_some()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.smart_layout_preview.is_none()
    }

    pub(super) fn open_in_memory(
        &mut self,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.can_open_in_memory(c)
            || view_pin.is_some_and(|pin| !pin.matches(self))
        {
            return;
        }
        self.run_recheck = None;
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let draft = self.document.editable().expect("checked editable draft");
        let authored_check = field_check::Finding::new(draft, c);
        // Discover the actual referenced declarations, not every declared input.
        // This is a presentation hint only: the coordinator still exclusively
        // admits the operation, its bindings, limits and both syntactic arms.
        let references = referenced(draft.document().body());
        let files = files::Files::of(draft, draft.document(), self.locale, c);
        let referenced: Vec<_> = draft
            .document()
            .variables()
            .iter()
            .filter(|v| {
                v.scope == Scope::Input && references.contains(&v.id) && !files.covers(&v.id)
            })
            .collect();
        // Only submit referenced host scalars. Lists and JSON are produced inside the run.
        let unsupported_inputs = referenced.len() > 256
            || referenced.iter().any(|v| {
                !matches!(
                    v.ty,
                    Scalar::Text | Scalar::Boolean | Scalar::Integer | Scalar::Date
                )
            });
        let theme = self.theme();
        let names = file_form::name_counts(draft.document().variables());
        let inputs: Vec<_> = if unsupported_inputs {
            Vec::new()
        } else {
            referenced
                .into_iter()
                .map(|var| {
                    let label = self.locale.label(match var.ty {
                        Scalar::Boolean => {
                            Msg::Source("Boolean · true / false", "Boolean · true / false")
                        }
                        Scalar::Integer => {
                            Msg::Source("Integer for this run", "Số nguyên cho lượt chạy")
                        }
                        Scalar::Date => Msg::Source("Date · YYYY-MM-DD", "Ngày · YYYY-MM-DD"),
                        _ => {
                            Msg::Source("Text input for this run", "Văn bản đầu vào của lượt chạy")
                        }
                    });
                    let field = c.new(|cx| {
                        if var.ty == Scalar::Text {
                            TextInput::new(theme, "", label, cx)
                        } else {
                            TextInput::single_line(theme, "", label, cx)
                        }
                        .with_accessible_name(format!(
                            "{} · {label}",
                            file_form::variable_label(var, &names)
                        ))
                    });
                    let watch =
                        TextInput::observe_committed_changes(&field, c, |_, cx| cx.notify());
                    RunInput {
                        id: var.id.clone(),
                        name: var.name.clone(),
                        ty: var.ty,
                        field,
                        _watch: watch,
                    }
                })
                .collect()
        };
        let launch = c.focus_handle().tab_stop(true);
        let back = c.focus_handle().tab_stop(true);
        let focused = authored_check
            .as_ref()
            .map(|finding| finding.focus.clone())
            .or_else(|| inputs.first().map(|input| input.field.focus_handle(c)))
            .or_else(|| files.first_focus())
            .unwrap_or_else(|| {
                if unsupported_inputs {
                    back.clone()
                } else {
                    launch.clone()
                }
            });
        self.in_memory = Some(Panel {
            pin,
            origin: w.focused(c).unwrap_or_else(|| self.focus.clone()),
            launch,
            stop: c.focus_handle().tab_stop(true),
            back,
            controls: run_results::Controls::new(c),
            tools: tools::Tools::new(c),
            setup_scroll: ScrollHandle::new(),
            setup_history_focus: c.focus_handle().tab_stop(true),
            dock_toggle: c.focus_handle().tab_stop(true),
            dock_chip: c.focus_handle().tab_stop(true),
            reveal_observation: c.focus_handle().tab_stop(true),
            observe: c.focus_handle().tab_stop(true),
            observing: false,
            run_again: c.focus_handle().tab_stop(true),
            collapsed: false,
            forced_compact: !Panel::can_expand(w),
            dock_return: None,
            inputs,
            files,
            validate_inputs: false,
            unsupported_inputs,
            authored_check,
            #[cfg(test)]
            hold_terminal_delivery: Rc::new(std::cell::Cell::new(false)),
            #[cfg(test)]
            observation_batch_limit: Rc::new(std::cell::Cell::new(16)),
            #[cfg(test)]
            worker_pause: Rc::default(),
            active: None,
        });
        let focus = if !Panel::can_expand(w) {
            self.in_memory
                .as_ref()
                .expect("new Run visit")
                .compact_back()
        } else {
            focused
        };
        w.focus(&focus, c);
        c.notify();
    }

    /// The user's Run: a workflow that asks for nothing starts at once. Any
    /// Input, file or finding keeps the setup open, so a grant is never implied.
    pub(super) fn run_in_memory(
        &mut self,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.in_memory.is_some() {
            return;
        }
        self.open_in_memory(view_pin, w, c);
        if self.in_memory.as_ref().is_some_and(|panel| {
            panel.active.is_none() && panel.inputs.is_empty() && panel.files.is_empty()
        }) {
            // Refuses by itself while a finding or an unsupported Input is open.
            self.start_in_memory(w, c);
        }
    }

    fn close_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(panel) = self.in_memory.take() {
            if panel.pin.matches(self) {
                let pin = panel.pin;
                let origin = panel.origin;
                w.focus(&self.focus, c);
                c.on_next_frame(w, move |s, w, c| {
                    if pin.matches(s)
                        && s.in_memory.is_none()
                        && w.is_window_active()
                        && s.focus.is_focused(w)
                        && origin.is_rendered(w)
                    {
                        w.focus(&origin, c);
                    }
                });
            }
            c.notify();
        }
    }

    /// Retire this exact report, then open a fresh visit of the current draft.
    /// Prior input values are never carried over: a run that needs inputs stops
    /// at its setup, any other starts from the new visit's own launch control.
    fn invoke_run_again(
        &mut self,
        identity: RunIdentity,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !painted.is_rendered(w)
            || !self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && &panel.run_again == painted
                    && panel.active.as_ref().is_some_and(|active| {
                        active.identity == identity && active.report.is_some()
                    })
            })
        {
            return;
        }
        self.close_in_memory(w, c);
        self.run_in_memory(None, w, c);
    }

    fn invoke_in_memory_action(
        &mut self,
        painted: &FocusHandle,
        stopping: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && if stopping {
                        &panel.stop == painted
                            && panel.active.as_ref().is_some_and(|active| {
                                active.report.is_none()
                                    && !active.requested_stop
                                    && !active.disconnected
                            })
                    } else {
                        &panel.launch == painted
                            && panel.active.is_none()
                            && panel.authored_check.is_none()
                            && !panel.unsupported_inputs
                    }
            });
        if valid {
            if stopping {
                self.stop_in_memory(w, c);
            } else {
                self.start_in_memory(w, c);
            }
        }
    }

    /// Whether a view tab may close this visit: never while work is running.
    pub(super) fn can_leave_results(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            panel.current(self)
                && panel
                    .active
                    .as_ref()
                    .is_none_or(|active| active.report.is_some() || active.disconnected)
        })
    }

    pub(super) fn leave_results(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if w.is_window_active() && self.can_leave_results() {
            self.close_in_memory(w, c);
        }
    }

    fn invoke_in_memory_back(
        &mut self,
        painted: &FocusHandle,
        results: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && if results {
                        &panel.controls.back == painted
                            && panel
                                .active
                                .as_ref()
                                .is_some_and(|active| active.report.is_some())
                    } else {
                        &panel.back == painted
                            && panel
                                .active
                                .as_ref()
                                .is_none_or(|active| active.report.is_none())
                    }
            });
        if valid {
            self.close_in_memory(w, c);
        }
    }

    fn invoke_in_memory_tab(
        &mut self,
        identity: RunIdentity,
        tab: run_results::NativeTab,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !painted.is_rendered(w)
            || !self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && panel.controls.tab_focus(tab) == painted
                    && panel.active.as_ref().is_some_and(|active| {
                        active.identity == identity && active.report.is_some()
                    })
            })
        {
            return;
        }
        let panel = self
            .in_memory
            .as_mut()
            .expect("validated exact report visit");
        panel.controls.select_tab(tab);
        w.focus(painted, c);
        c.notify();
    }

    /// Open, turn or close a page of this exact report. Reads nothing new:
    /// the values were already published to this visit. A stopped run has no
    /// output left to open, only its log and its step trace.
    fn invoke_in_memory_page(
        &mut self,
        identity: RunIdentity,
        step: run_results::PageStep,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !painted.is_rendered(w)
            || !self
                .in_memory
                .as_ref()
                .is_some_and(|panel| panel.current(self) && !panel.compact(w))
        {
            return;
        }
        let Some(panel) = self.in_memory.as_mut() else {
            return;
        };
        let Some(report) = panel
            .active
            .as_ref()
            .filter(|active| active.identity == identity)
            .and_then(|active| active.report.as_ref())
        else {
            return;
        };
        if let Some(focus) = panel.controls.turn(step, painted, report) {
            w.focus(&focus, c);
            c.notify();
        }
    }

    /// Callers prove the painted control first: the setup's own Run, or Run
    /// again on the report this visit just replaced.
    fn start_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if panel.active.is_some()
            || panel.authored_check.is_some()
            || panel.unsupported_inputs
            || !panel.pin.matches(self)
            || !w.is_window_active()
            || panel
                .inputs
                .iter()
                .any(|input| input.field.read(c).is_composing())
        {
            self.in_memory = Some(panel);
            return;
        }
        let mut inputs = HashMap::new();
        let mut sent_inputs = Vec::with_capacity(panel.inputs.len());
        for (index, input) in panel.inputs.iter().enumerate() {
            let Ok(value) = input.parse(c) else {
                panel.validate_inputs = true;
                panel.setup_scroll.scroll_to_item(index);
                w.focus(&input.field.focus_handle(c), c);
                self.in_memory = Some(panel);
                c.notify();
                return;
            };
            sent_inputs.push(run_results::SentInput::capture(
                input.id.clone(),
                &input.name,
                input.kind(),
                input.field.read(c).value(),
            ));
            inputs.insert(input.id.clone(), value);
        }
        if let Some((row, focus)) = panel.files.missing() {
            panel
                .setup_scroll
                .scroll_to_item(panel.inputs.len() + 1 + row);
            w.focus(&focus, c);
            self.in_memory = Some(panel);
            c.notify();
            return;
        }
        let draft = self.document.editable().expect("matching draft pin");
        let Ok(wire) = draft.portable_test_wire() else {
            self.in_memory = Some(panel);
            return;
        };
        let hash: [u8; 32] = Sha256::digest(&wire).into();
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        let Some(next) = self
            .in_memory_generation
            .checked_add(1)
            .and_then(NonZeroU64::new)
        else {
            self.in_memory = Some(panel);
            return;
        };
        let Some((visit, receipt, control)) = in_memory_run_visit::RunVisit::capture(self, next)
        else {
            self.in_memory = Some(panel);
            return;
        };
        let direct = panel.inputs.is_empty() && panel.files.is_empty();
        // A file of the allowed size takes seconds to read, sort and join.
        let seconds = if panel.files.is_empty() { 2 } else { 30 };
        let entry = entry::Entry::begin(&self.document, &panel.files);
        let (grants, chosen) = match panel.files.grant(RunKey {
            workflow_id: workflow.clone(),
            revision,
            revision_hash: hash,
            generation: next.get(),
        }) {
            Ok(granted) => granted,
            Err(focus) => {
                w.focus(&focus, c);
                self.in_memory = Some(panel);
                c.notify();
                return;
            }
        };
        for input in chosen {
            sent_inputs.push(run_results::SentInput::capture(
                input.id.clone(),
                &input.name,
                if input.folder {
                    "FolderPath"
                } else {
                    "FilePath"
                },
                &input.path,
            ));
            inputs.insert(
                input.id,
                if input.folder {
                    Value::FolderPath(input.path)
                } else {
                    Value::FilePath(input.path)
                },
            );
        }
        let columns = self.run_columns();
        let pause = pause::Pause::default();
        let waits = pause.watch(
            self.document
                .editable()
                .expect("matching draft pin")
                .document()
                .body(),
        );
        panel.inputs.clear();
        panel.setup_scroll.set_offset(point(px(0.), px(0.)));
        self.in_memory_generation = next.get();
        panel.tools.reset();
        panel.active = Some(Active {
            visit,
            receipt: receipt.clone(),
            workflow: workflow.clone(),
            revision,
            identity: RunIdentity {
                run: next,
                attempt: NonZeroU64::MIN,
                revision: hash,
            },
            observed: VecDeque::new(),
            missed_events: false,
            loops: loop_progress::Position::default(),
            pause,
            waiting: None,
            sent_inputs,
            entry: entry.listed(self.run_log.as_ref()),
            direct,
            summary: None,
            requested_stop: false,
            disconnected: false,
            report: None,
            ended: None,
        });
        let stop = panel.stop.clone();
        #[cfg(test)]
        let hold_terminal_delivery = panel.hold_terminal_delivery.clone();
        #[cfg(test)]
        let observation_batch_limit = panel.observation_batch_limit.clone();
        #[cfg(test)]
        let hold = panel.worker_pause.take();
        self.in_memory = Some(panel);
        w.focus(&stop, c);
        c.notify();
        // The immutable wire and synthetic/user-provided values stay in memory.
        // The Runtime coordinator performs whole-document preflight before any step.
        let (events, observations) = mpsc::sync_channel(16);
        let (terminal, report) = mpsc::sync_channel(1);
        let deadline = Deadline::after(Duration::from_secs(seconds)).expect("valid fixed duration");
        let executor = c.background_executor().clone();
        // A test may hold the worker between two events. It then needs a real
        // thread, because TestApp runs background tasks on the test's own.
        #[cfg(test)]
        let threaded = hold.is_some();
        let worker = move || {
            let result = runtime_v1::run_with_waits(
                Request {
                    workflow: &wire,
                    workflow_id: &workflow,
                    revision,
                    revision_hash: hash,
                    generation: next.get(),
                    inputs: &inputs,
                    control: &control,
                    deadline,
                },
                Host {
                    columns: &columns,
                    files: &grants,
                    today: crate::today::today(),
                    person: None,
                },
                &|update| {
                    #[cfg(test)]
                    let ordinal = update.ordinal;
                    waits.observe(&update.event);
                    // A full inbox drops the event. It never blocks the run.
                    let _ = events.try_send(update);
                    #[cfg(test)]
                    if let Some(hold) = &hold {
                        hold.pass(ordinal);
                    }
                },
            );
            let _ = terminal.try_send(result);
        };
        #[cfg(test)]
        if threaded {
            std::thread::spawn(worker);
        } else {
            executor.spawn(async move { worker() }).detach();
        }
        #[cfg(not(test))]
        executor.spawn(async move { worker() }).detach();
        c.spawn_in(w, async move |this, cx| {
            loop {
                let poll_terminal = || match report.try_recv() {
                    Ok(report) => (Some(report), false),
                    Err(mpsc::TryRecvError::Empty) => (None, false),
                    Err(mpsc::TryRecvError::Disconnected) => (None, true),
                };
                // Native TestApp can observe real channel events before the
                // terminal publication. No worker, report or timing is replaced.
                #[cfg(test)]
                let (completed, disconnected) = if hold_terminal_delivery.get() {
                    (None, false)
                } else {
                    poll_terminal()
                };
                #[cfg(not(test))]
                let (completed, disconnected) = poll_terminal();
                // TestApp may expose fewer genuine observed channel events
                // per UI poll. Never synthesize events, pause or delay Runtime.
                #[cfg(test)]
                let observation_limit = observation_batch_limit.get();
                #[cfg(not(test))]
                let observation_limit = 16;
                let updates: Vec<_> = observations.try_iter().take(observation_limit).collect();
                let continuing = this.update_in(cx, |s, w, c| {
                    s.apply_in_memory_observation(
                        &receipt,
                        next,
                        updates,
                        (completed, disconnected),
                        w,
                        c,
                    )
                });
                if !matches!(continuing, Ok(true)) {
                    break;
                }
                executor.timer(Duration::from_millis(16)).await;
            }
        })
        .detach();
    }

    fn apply_in_memory_observation(
        &mut self,
        receipt: &in_memory_run_visit::Receipt,
        generation: NonZeroU64,
        updates: Vec<StepUpdate>,
        terminal: (Option<RunReport>, bool),
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(mut panel) = self.in_memory.take() else {
            return false;
        };
        let compact = panel.compact(w);
        let Some(active) = panel.active.as_mut() else {
            self.in_memory = Some(panel);
            return false;
        };
        if !active.visit.accepts(self, receipt, generation) {
            // A retired task cannot close a newer modal.
            self.in_memory = Some(panel);
            return false;
        }
        let mut changed = false;
        let (completed, disconnected) = terminal;
        for update in updates {
            if update.workflow_id != active.workflow
                || update.revision != active.revision
                || update.generation != generation.get()
                || active
                    .latest()
                    .is_some_and(|last| update.ordinal <= last.ordinal)
            {
                continue;
            }
            active.observe(update);
            changed = true;
        }
        let waiting = active.pause.left();
        if active.waiting != waiting {
            active.waiting = waiting;
            changed = true;
        }
        if let Some(mut finished) = completed
            && finished.workflow_id == active.workflow
            && finished.revision == active.revision
            && finished.generation == generation.get()
            && active.visit.finish(self, receipt, generation)
        {
            // Only this accepted terminal publication can retain metadata.
            // No retired/disconnected callback, blocked Studio check or
            // unobserved cancellation can invent an archive outcome.
            run_results::RunHistory::record(
                &mut self.in_memory_history,
                &self.document_session,
                &finished,
                active.requested_stop,
            );
            active
                .entry
                .finish(self.document.editable(), &finished, self.locale);
            // A Stop request cannot be followed by newly presented results.
            // The log says what the run did until then, so it stays.
            if active.requested_stop {
                finished.outputs.clear();
            }
            active.summary = self
                .document
                .editable()
                .map(|draft| run_summary::Summary::capture(draft, &finished, self.locale, c));
            panel.controls.offer_values(&finished, c);
            active.report = Some(Arc::new(finished));
            active.ended = Some(c.background_executor().now());
            w.focus(
                if compact {
                    &panel.controls.back
                } else {
                    &panel.controls.reading
                },
                c,
            );
            changed = true;
        }
        if disconnected && active.report.is_none() {
            active.disconnected = true;
            active.entry.lost();
            active.sent_inputs.clear();
            w.focus(&panel.back, c);
            changed = true;
        }
        let keep_polling = active.report.is_none() && !active.disconnected;
        self.in_memory = Some(panel);
        if changed {
            c.notify();
        }
        keep_polling
    }

    fn stop_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if let Some(active) = panel.active.as_mut()
            && active
                .visit
                .request_stop(self, &active.receipt, active.identity.run)
        {
            active.requested_stop = true;
            active.sent_inputs.clear();
            w.focus(&panel.back, c);
            c.notify();
        }
        self.in_memory = Some(panel);
    }

    fn restore_dock_focus(
        &mut self,
        toggle: FocusHandle,
        candidate: Option<FocusHandle>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        c.on_next_frame(w, move |s, w, c| {
            let Some(p) = s
                .in_memory
                .as_ref()
                .filter(|p| p.current(s) && p.dock_toggle == toggle && !p.compact(w))
            else {
                return;
            };
            if !w.is_window_active() || !toggle.is_focused(w) {
                return;
            }
            let default = p.expanded_default_focus(c);
            let focus = candidate.filter(|f| f.is_rendered(w)).unwrap_or(default);
            if focus.is_rendered(w) {
                w.focus(&focus, c);
            }
        });
    }

    pub(super) fn reconcile_in_memory_dock_focus(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let forced = !Panel::can_expand(w);
        let Some(panel) = self.in_memory.as_mut() else {
            return;
        };
        if panel.forced_compact == forced {
            return;
        }
        panel.forced_compact = forced;
        if forced {
            if !panel.collapsed {
                panel.dock_return = w.focused(c);
            }
            w.focus(&panel.compact_back(), c);
        } else if !panel.collapsed {
            let toggle = panel.dock_toggle.clone();
            let candidate = panel.dock_return.take();
            w.focus(&toggle, c);
            self.restore_dock_focus(toggle, candidate, w, c);
        } else {
            w.focus(&panel.dock_toggle, c);
        }
    }

    fn toggle_in_memory_dock(
        &mut self,
        painted: &FocusHandle,
        expected_collapsed: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !Panel::can_expand(w)
            || !painted.is_rendered(w)
            || !self.in_memory.as_ref().is_some_and(|p| {
                p.current(self) && p.dock_toggle == *painted && p.collapsed == expected_collapsed
            })
        {
            return;
        }
        let p = self.in_memory.as_mut().expect("validated exact run visit");
        if p.collapsed {
            p.collapsed = false;
            let candidate = p.dock_return.take();
            let toggle = p.dock_toggle.clone();
            w.focus(&toggle, c);
            self.restore_dock_focus(toggle, candidate, w, c);
        } else {
            p.dock_return = w.focused(c);
            p.collapsed = true;
            w.focus(&p.dock_toggle, c);
        }
        c.notify();
    }

    fn compact_run_line(&self, panel: &Panel, c: &Context<Self>) -> (AnyElement, Vec<FocusHandle>) {
        let theme = self.theme();
        let l = self.locale;
        let msg = |en, vi| l.label(Msg::Source(en, vi));
        let phase = panel
            .execution_status(self)
            .expect("current compact Run visit");
        let status = phase.label(l);
        let stoppable = panel.active.as_ref().is_some_and(|active| {
            active.report.is_none() && !active.requested_stop && !active.disconnected
        });
        let can_expand = !panel.forced_compact;
        let expand = panel.dock_toggle.clone();
        let key_expand = expand.clone();
        let click_expand = expand.clone();
        let stop = panel.stop.clone();
        let key_stop = stop.clone();
        let click_stop = stop.clone();
        let back = panel.compact_back();
        let key_back = back.clone();
        let click_back = back.clone();
        let results = panel.report_ready();
        let order = can_expand
            .then_some(expand.clone())
            .into_iter()
            .chain(stoppable.then_some(stop.clone()))
            .chain(Some(back.clone()))
            .collect();
        let expand_label = msg("Expand Run dock", "Mở rộng vùng Chạy");
        let stop_label = msg("Stop", "Dừng");
        let back_label = msg("Back", "Quay lại");
        let line = div()
            .id("runtime-v1-compact-line")
            .debug_selector(|| "runtime-v1-compact-line".into())
            .role(Role::Group)
            .aria_label(msg("Collapsed Run dock", "Vùng Chạy thu gọn"))
            .flex()
            .items_center()
            .size_full()
            .min_w_0()
            .gap_1()
            .px_2()
            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                if e.keystroke.key == "f5" && e.keystroke.modifiers == Modifiers::shift() {
                    if stoppable && !e.is_held {
                        s.invoke_in_memory_action(&key_stop, true, w, c);
                    }
                } else if e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && e.keystroke.key == "escape"
                {
                    s.invoke_in_memory_back(&key_back, results, w, c);
                } else if e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    if can_expand && key_expand.is_focused(w) {
                        s.toggle_in_memory_dock(&key_expand, true, w, c);
                    } else if stoppable && key_stop.is_focused(w) {
                        s.invoke_in_memory_action(&key_stop, true, w, c);
                    } else if key_back.is_focused(w) {
                        s.invoke_in_memory_back(&key_back, results, w, c);
                    } else {
                        return;
                    }
                } else {
                    return;
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(
                div()
                    .id("run-dock-compact-status")
                    .flex_1()
                    .min_w_0()
                    .role(Role::Status)
                    .aria_label(status)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(phase.icon().glyph(phase.tone(theme)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(match panel.time_left(self) {
                                Some(left) => format!("{status} · {left}"),
                                None => status.to_owned(),
                            }),
                    ),
            )
            .when(can_expand, |line| {
                line.child(
                    button(theme, (ElementId::from(&expand), "run-dock-expand"))
                        .debug_selector(|| "run-dock-expand".into())
                        .track_focus(&expand)
                        .aria_label(expand_label)
                        .aria_keyshortcuts("Control+J")
                        .px_2()
                        .child(Icon::Right.glyph(theme.accent))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .on_click(c.listener(move |s, _, w, c| {
                            s.toggle_in_memory_dock(&click_expand, true, w, c)
                        })),
                )
            })
            .when(!can_expand, |line| {
                line.child(
                    div()
                        .id("run-dock-compact-resize-hint")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .role(Role::Label)
                        .aria_label(msg(
                            "Enlarge window to expand Run dock",
                            "Tăng kích thước cửa sổ để mở vùng Chạy",
                        ))
                        .child(msg("Resize to expand", "Tăng kích thước")),
                )
            })
            .when(stoppable, |line| {
                line.child(
                    button(theme, (ElementId::from(&stop), "run-dock-stop"))
                        .debug_selector(|| "run-dock-stop".into())
                        .track_focus(&stop)
                        .aria_label(stop_label)
                        .aria_keyshortcuts("Shift+F5")
                        .px_2()
                        .child(stop_label)
                        .on_click(c.listener(move |s, _, w, c| {
                            s.invoke_in_memory_action(&click_stop, true, w, c)
                        })),
                )
            })
            .child(
                button(theme, (ElementId::from(&back), "run-dock-back"))
                    .debug_selector(|| "run-dock-back".into())
                    .track_focus(&back)
                    .aria_label(back_label)
                    .px_2()
                    .child(back_label)
                    .on_click(c.listener(move |s, _, w, c| {
                        s.invoke_in_memory_back(&click_back, results, w, c)
                    })),
            );
        (line.into_any_element(), order)
    }

    fn run_summary_reveal_bounds(&self, node: &Id, w: &Window) -> Option<Bounds<Pixels>> {
        let viewport = self.scroll.bounds();
        if viewport.size.width <= px(0.) || viewport.size.height <= px(0.) {
            return None;
        }
        self.canvas_controls
            .borrow()
            .get(&format!("node-{}", node.as_str()))
            .filter(|control| {
                control.drawn && control.node.as_ref() == Some(node) && control.focus.is_rendered(w)
            })
            .map(|control| control.bounds.get())
            .filter(|b| b.size.width > px(0.) && b.size.height > px(0.))
    }

    fn invoke_run_summary_reveal(
        &mut self,
        identity: RunIdentity,
        node: &Id,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !painted.is_rendered(w)
            || !self.in_memory.as_ref().is_some_and(|p| {
                p.current(self)
                    && !p.compact(w)
                    && p.controls.section == run_results::NativeTab::Summary
                    && p.active.as_ref().is_some_and(|active| {
                        active.identity == identity
                            && active.report.is_some()
                            && active.summary.as_ref().is_some_and(|s| {
                                s.steps
                                    .iter()
                                    .any(|step| &step.id == node && &step.focus == painted)
                            })
                    })
            })
        {
            return;
        }
        self.reveal_reported_step(node, painted, w, c);
    }

    /// The caller has checked the run visit and the painted control.
    fn reveal_reported_step(
        &mut self,
        node: &Id,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(bounds) = self.run_summary_reveal_bounds(node, w) else {
            return;
        };
        // Same existing authored Designer scroll route, no selection, edit,
        // Run call, focus transfer to locked authoring controls, or zoom reset.
        self.reveal(bounds, w);
        self.in_memory
            .as_mut()
            .unwrap()
            .active
            .as_mut()
            .unwrap()
            .summary
            .as_mut()
            .unwrap()
            .revealed = Some(node.clone());
        w.focus(painted, c);
        c.notify();
    }

    fn run_dock_theme_probe(_c: &App, _upper: bool) -> Option<AnyElement> {
        #[cfg(test)]
        if let Some(probe) = _c.try_global::<RunDockThemeProbe>() {
            let slot = if _upper {
                probe.upper.clone()
            } else {
                probe.dock.clone()
            };
            return Some(
                gpui::canvas(
                    move |_, window, _| {
                        slot.set(Some(window.text_style().color));
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size(px(1.))
                .into_any_element(),
            );
        }
        None
    }

    // A blocked click above the dock deliberately returns to the current
    // report. Preventing the mouse default alone can leave focus on a valid
    // collapse/tab control, in which case the keyboard fallback never runs.
    fn recover_terminal_scrim_focus(
        &self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(panel) = self.in_memory.as_ref().filter(|p| {
            p.current(self) && p.dock_toggle == *painted && p.report_ready() && !p.compact(w)
        }) else {
            return;
        };
        if let Some(target) = [&panel.controls.reading, &panel.controls.back]
            .into_iter()
            .find(|focus| focus.is_rendered(w))
        {
            w.focus(target, c);
        }
    }

    fn in_memory_dock_host(
        &self,
        window: &Window,
        c: &Context<Self>,
        panel: &Panel,
        content: AnyElement,
        navigation: DockNavigation,
        setup_scroll: Option<(ScrollHandle, usize)>,
    ) -> AnyElement {
        let DockNavigation {
            mut order,
            mut additional_focus,
            rows,
            placed,
        } = navigation;
        let tools_shown = panel.tools_shown(window);
        if tools_shown {
            order.insert(0, panel.tools.focus().clone());
            additional_focus.extend_from_slice(panel.tools.all());
        }
        let theme = self.theme();
        let l = self.locale;
        let height = f32::from(window_frame::screen_size(window).height);
        // The dock is a bounded sibling, never an overlay over Canvas.
        // At compact heights preserve at least its reachable report
        // footer; the upper authored view retains the remaining aperture.
        let compact = panel.compact(window);
        let toggle = panel.dock_toggle.clone();
        let key_toggle = toggle.clone();
        let expected_collapsed = panel.collapsed;
        let summary_nav = panel
            .active
            .as_ref()
            .and_then(|active| Some((active, active.summary.as_ref()?, active.report.as_ref()?)))
            .filter(|_| {
                panel.controls.section == run_results::NativeTab::Summary
                    && !panel.controls.reading_output()
                    && panel.tool(window) == tools::Tool::Run
            })
            .map(|(active, summary, report)| {
                (
                    run_results::native_summary_outer_slot(
                        report,
                        if active.requested_stop {
                            StopProgress::Requested
                        } else {
                            StopProgress::Unrequested
                        },
                    ),
                    panel.controls.scroll.clone(),
                    summary.scroll.clone(),
                    summary
                        .steps
                        .iter()
                        .map(|step| step.focus.clone())
                        .collect::<Vec<_>>(),
                )
            });
        let click_toggle = toggle.clone();
        // Compact head wraps status and metadata into distinct measured rows.
        let narrow_head = f32::from(window_frame::screen_size(window).width) < 620.;
        let phase = panel
            .execution_status(self)
            .expect("current Run dock visit");
        let phase_label = phase.label(l);
        // The sentence points at the report, so it stays with the report.
        let detail = phase
            .detail(l)
            .filter(|_| panel.tool(window) == tools::Tool::Run)
            // A run can succeed without results; then there is nothing below.
            .filter(|_| {
                !matches!(phase, ExecutionStatus::Succeeded)
                    || panel
                        .active
                        .as_ref()
                        .and_then(|active| active.report.as_ref())
                        .is_some_and(|report| !report.outputs.is_empty())
            });
        // Not part of the live status: it would be read out every second.
        let time_left = panel.time_left(self);
        let terminal = panel.report_ready();
        let meta = if let Some(active) = &panel.active {
            format!(
                "{} #{} · {} {}",
                l.label(Msg::Source("Run", "Lượt chạy")),
                active.identity.run.get(),
                l.label(Msg::Source("revision", "phiên bản")),
                active.revision
            )
        } else {
            l.label(Msg::Source(
                "Current draft · not run yet",
                "Bản nháp hiện tại · chưa chạy",
            ))
            .to_owned()
        };
        let again = panel
            .active
            .as_ref()
            .filter(|_| terminal && !compact)
            .map(|active| (active.identity, panel.run_again.clone(), active.direct));
        if !compact {
            order.insert(0, toggle.clone());
            if let Some((_, focus, _)) = &again {
                order.insert(1, focus.clone());
            }
        }
        if self.toolbar_stop_available() {
            order.push(self.runtime_run_trigger.clone());
        }
        if self.toolbar_can_expand_dock() {
            order.push(panel.dock_chip.clone());
        }
        if self.bar_run_ready() {
            order.push(self.runtime_run_trigger.clone());
        }
        if !compact && self.live_reveal_receipt(panel).is_some() {
            order.push(panel.reveal_observation.clone());
        }
        if !compact && panel.observer_available() {
            order.push(panel.observe.clone());
        }
        let dock_height = if compact {
            44_f32.min(height)
        } else {
            (height * 0.36)
                .clamp(220., 340.)
                .min((height - 72.).max(0.))
        };
        // Every phase of the visit keeps the incumbent authored workbench, so
        // starting or finishing a run moves nothing. No separate panel state,
        // fake Inspector or duplicate layout solver. The host stays locked;
        // very short apertures retain the bare Designer so Back stays usable.
        let shared =
            height >= 430. && self.workbench.drawer != Some(crate::workbench::Side::Bottom);
        let width = f32::from(window_frame::screen_size(window).width).floor() as i32;
        let mut shell = self.measure_shell(window, c.text_scale_factor());
        // R4 puts the Run dock in the centre column, below the Canvas. Use it
        // whenever that column can hold the one-line head; otherwise the dock
        // spans the window and the panels end above it.
        let centred = shared && shell.layout.drawer.is_none() && shell.layout.canvas.w >= 620;
        // The ground below the sheets stays under the dock as well.
        let status = match shell.layout.chrome.status {
            full if !shared || full == 0 => 0,
            full => full,
        };
        if shared {
            if !centred {
                shell = self.measure_shell_in_aperture(
                    window,
                    c.text_scale_factor(),
                    (
                        width,
                        (height - dock_height - status as f32).max(0.).floor() as i32,
                    ),
                );
            }
            shell.layout.chrome.status = status;
            shell.layout.canvas.h = (height
                - dock_height
                - status as f32
                - (shell.layout.chrome.tabs
                    + shell.layout.chrome.toolbar
                    + shell.layout.chrome.subflow) as f32)
                .max(0.)
                .floor() as i32;
        } else {
            let chrome = if height >= 430. {
                (shell.layout.chrome.tabs + shell.layout.chrome.toolbar) as f32
            } else {
                0.
            };
            let upper_height = (height - dock_height - chrome).max(0.);
            shell.layout.canvas.h = upper_height.floor() as i32;
            shell.layout.canvas.w = width;
        }
        let (dock_left, dock_width) = (shell.layout.canvas.x, shell.layout.canvas.w);
        // Ground between the Canvas and a dock that shares its column.
        let gap = if centred { status as f32 } else { 0. };
        if centred {
            shell.layout.canvas.h = (shell.layout.canvas.h - status).max(0);
        }
        // R4 Run phases share the real
        // Designer; the incumbent run visit stays locked until Back.
        // Neither a focus traversal nor a pointer on the upper preview
        // can acquire authoring authority.
        self.canvas_controls
            .borrow_mut()
            .values_mut()
            .for_each(|control| control.drawn = false);
        let draft = self.document.editable().expect("current run draft");
        let designer = if shared {
            self.editor_body_above(
                &shell,
                theme,
                if centred { dock_height + gap } else { 0. },
                c,
            )
            .into_any_element()
        } else {
            self.designer(draft, &shell, theme, c).into_any_element()
        };
        let scrim = |id| {
            let painted = panel.dock_toggle.clone();
            let painted_right = painted.clone();
            div()
                .id(id)
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    c.listener(move |s, _, w, c| {
                        s.recover_terminal_scrim_focus(&painted, w, c);
                        w.prevent_default();
                        c.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    c.listener(move |s, _, w, c| {
                        s.recover_terminal_scrim_focus(&painted_right, w, c);
                        w.prevent_default();
                        c.stop_propagation();
                    }),
                )
        };

        let dock = div()
            .id("runtime-v1-run-dock")
            .debug_selector(|| "runtime-v1-run-dock".into())
            .role(Role::Group)
            .aria_label(l.label(Msg::Source("Run", "Chạy")))
            .relative()
            .children(Self::run_dock_theme_probe(c, false))
            .flex()
            .flex_col()
            .flex_none()
            .h(px(dock_height))
            .min_w_0()
            .bg(rgb(theme.workspace))
            .when(centred && !shell.layout.focus, |dock| {
                dock.rounded(px(metrics::CARD_RADIUS))
            })
            .when(!centred || shell.layout.focus, |dock| {
                dock.border_t_1().border_color(rgb(theme.border))
            })
            .when(tools_shown, |dock| {
                dock.children(self.run_tool_strip(panel, theme, c))
            })
            .when(!compact, |dock| {
                let meta_view = |value: String| {
                    div()
                        .id("run-dock-head-meta")
                        .debug_selector(|| "run-dock-head-meta".into())
                        .role(Role::Label)
                        .aria_label(value.clone())
                        .min_w_0()
                        .truncate()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(value)
                };
                let status_selector = if terminal {
                    "run-results-status"
                } else {
                    "runtime-v1-phase"
                };
                let status = div()
                    .id("run-dock-head-status")
                    .when_some(detail, |status, detail| status.aria_description(detail))
                    .debug_selector(move || status_selector.into())
                    .role(Role::Status)
                    .aria_label(phase_label)
                    .flex()
                    .items_center()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .child(run_rows::disc(phase.icon(), phase.tone(theme)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_height(px(16.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(phase_label),
                            )
                            .when_some(
                                time_left
                                    .or(detail.map(str::to_owned))
                                    .filter(|_| !narrow_head),
                                |text, detail| {
                                    text.child(
                                        div()
                                            .truncate()
                                            .text_size(px(metrics::CAPTION))
                                            .text_color(rgb(theme.muted))
                                            .child(detail),
                                    )
                                },
                            ),
                    );
                let collapse_label = l.label(Msg::Source("Collapse Run dock", "Thu gọn vùng Chạy"));
                let collapse = button(theme, (ElementId::from(&toggle), "run-dock-collapse"))
                    .debug_selector(|| "run-dock-collapse".into())
                    .track_focus(&toggle)
                    .aria_label(collapse_label)
                    .aria_keyshortcuts("Control+J")
                    .px_2()
                    .tooltip(super::commands::tip(theme, collapse_label))
                    .child(Icon::Down.glyph(theme.muted))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(c.listener(move |s, _, w, c| {
                        s.toggle_in_memory_dock(&click_toggle, false, w, c)
                    }));
                let run_again =
                    again.map(|(identity, focus, direct)| {
                        let label = if direct {
                            l.label(Msg::Source("Run again", "Chạy lại"))
                        } else {
                            l.label(Msg::Source("Run again…", "Chạy lại…"))
                        };
                        let click = focus.clone();
                        let key = focus.clone();
                        button(theme, (ElementId::from(&focus), "run-dock-again"))
                            .debug_selector(|| "run-dock-again".into())
                            .track_focus(&focus)
                            .aria_label(label)
                            .tooltip(super::commands::tip(theme, label))
                            .h(px(28.))
                            .px_2()
                            .border_color(rgb(theme.control_outline))
                            .child(Icon::Start.glyph(theme.accent))
                            .when(!narrow_head, |control| control.child(label))
                            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(c.listener(move |s, _, w, c| {
                                s.invoke_run_again(identity, &click, w, c)
                            }))
                            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                                if e.keystroke.modifiers == Modifiers::default()
                                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                                {
                                    if !e.is_held {
                                        s.invoke_run_again(identity, &key, w, c);
                                    }
                                    w.prevent_default();
                                    c.stop_propagation();
                                }
                            }))
                    });
                let head = div()
                    .id("run-dock-head")
                    .debug_selector(|| "run-dock-head".into())
                    .flex()
                    .flex_col()
                    .flex_none()
                    .h(px(if narrow_head { 56. } else { 44. }))
                    .min_w_0()
                    .px_2()
                    .child(
                        div()
                            .id("run-dock-head-primary")
                            .debug_selector(|| "run-dock-head-primary".into())
                            .flex()
                            .flex_none()
                            .items_center()
                            .min_w_0()
                            .gap_2()
                            .h(px(if narrow_head { 32. } else { 43. }))
                            .child(status)
                            .when(!narrow_head, |row| {
                                row.child(meta_view(meta.clone()).flex_none())
                            })
                            .children(run_again)
                            .child(collapse),
                    )
                    .when(narrow_head, |header| header.child(meta_view(meta)));
                dock.child(head)
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(content),
            );
        let (centre_dock, full_dock) = if centred {
            (
                Some(
                    dock.absolute()
                        .bottom(px(status as f32))
                        .left(px(dock_left as f32))
                        .w(px(dock_width as f32)),
                ),
                None,
            )
        } else {
            (None, Some(dock))
        };

        div()
            .id("runtime-v1-docked-workbench")
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .bg(rgb(theme.ground))
            // The Run host is an alternate top-level render path, not a
            // child of Studio's normal themed root. Inherit the same actual
            // design tokens here in every phase; otherwise GPUI defaults
            // unstyled text to black (observed native dark-theme RED).
            .text_color(rgb(theme.ink))
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .capture_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                let key = &event.keystroke;
                if key.key == "j" && key.modifiers == Modifiers::control() {
                    if !event.is_held {
                        s.toggle_in_memory_dock(&key_toggle, expected_collapsed, w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                if !compact
                    && key_toggle.is_focused(w)
                    && key.modifiers == Modifiers::default()
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    if !event.is_held {
                        s.toggle_in_memory_dock(&key_toggle, expected_collapsed, w, c);
                    }
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
                let active: Vec<_> = order
                    .iter()
                    .enumerate()
                    .filter(|(_, focus)| focus.is_rendered(w))
                    .collect();
                if active.is_empty() {
                    return;
                }
                let current = active.iter().position(|(_, focus)| focus.is_focused(w));
                if key.key == "tab"
                    && (key.modifiers == Modifiers::default()
                        || key.modifiers == Modifiers::shift())
                {
                    let next = current.map_or(0, |at| {
                        (at + if key.modifiers.shift {
                            active.len() - 1
                        } else {
                            1
                        }) % active.len()
                    });
                    let (index, focus) = active[next];
                    if let Some((scroll, inputs)) = &setup_scroll
                        && index > 0
                        && index <= *inputs
                    {
                        scroll.scroll_to_item(index - 1);
                    }
                    if let Some((slot, outer, inner, steps)) = &summary_nav
                        && let Some(index) = steps.iter().position(|step| step == focus)
                    {
                        outer.scroll_to_item(*slot);
                        inner.scroll_to_item(index);
                    }
                    if let Some((scroll, rows)) = &rows
                        && let Some((index, _)) = rows.iter().find(|(_, row)| row == focus)
                    {
                        scroll.scroll_to_item(*index);
                    }
                    if let Some((scroll, places)) = &placed
                        && let Some(place) = places.iter().find(|place| &place.focus == focus)
                    {
                        place.reveal(scroll, w);
                    }
                    w.focus(focus, c);
                    w.prevent_default();
                    c.stop_propagation();
                } else if current.is_none()
                    && !additional_focus.iter().any(|focus| focus.is_focused(w))
                {
                    // Recover focus after a blocked authoring click/key to the
                    // current terminal report, not its incidental first Tab
                    // destination (the dock collapse control).
                    let recovery = s
                        .in_memory
                        .as_ref()
                        .filter(|p| {
                            p.current(s)
                                && p.dock_toggle == key_toggle
                                && p.report_ready()
                                && !p.compact(w)
                        })
                        .and_then(|p| {
                            [&p.controls.reading, &p.controls.back]
                                .into_iter()
                                .find(|target| active.iter().any(|(_, focus)| focus == target))
                        })
                        .unwrap_or(active[0].1);
                    w.focus(recovery, c);
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("runtime-v1-run-designer")
                    .debug_selector(|| "runtime-v1-run-designer".into())
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(Self::run_dock_theme_probe(c, true))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .when(height >= 430., |upper| {
                                upper.child(self.shell_bar(&shell, theme, c))
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .id(if shared && terminal {
                                        "runtime-terminal-shared-workbench"
                                    } else {
                                        "runtime-live-designer-aperture"
                                    })
                                    .debug_selector(move || {
                                        if shared && terminal {
                                            "runtime-terminal-shared-workbench".into()
                                        } else {
                                            "runtime-live-designer-aperture".into()
                                        }
                                    })
                                    .child(designer)
                                    .child(scrim("runtime-v1-readonly-designer-scrim"))
                                    // Above the scrim: the only live surface.
                                    .children(centre_dock.map(|dock| TabPlace::Below.wrap(dock))),
                            ),
                    ),
            )
            .when_some(full_dock, |root, dock| {
                root.child(TabPlace::Below.wrap(dock))
            })
            .into_any_element()
    }

    pub(super) fn in_memory_view(
        &self,
        panel: &Panel,
        window: &Window,
        c: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let l = self.locale;
        let msg = |en, vi| l.label(Msg::Source(en, vi));
        let title = msg("Run in memory", "Chạy trong bộ nhớ");
        if panel.compact(window) {
            let (line, order) = self.compact_run_line(panel, c);
            return self.in_memory_dock_host(
                window,
                c,
                panel,
                line,
                DockNavigation::new(order),
                None,
            );
        }
        if let Some(finding) = &panel.authored_check {
            let (content, order) = self.run_authored_field_check(panel, finding, c);
            return self.in_memory_dock_host(
                window,
                c,
                panel,
                content,
                DockNavigation::new(order),
                None,
            );
        }
        if let Some((content, navigation)) = self.run_tool_view(panel, window, c) {
            return self.in_memory_dock_host(window, c, panel, content, navigation, None);
        }
        if let Some(active) = &panel.active
            && let Some(report) = &active.report
        {
            let owner = c.entity().downgrade();
            let painted_back = panel.controls.back.clone();
            let reading = panel.controls.reading.clone();
            let back = panel.controls.back.clone();
            let tab = panel.controls.tab_focus(panel.controls.section).clone();
            let all_tabs = panel.controls.sections.clone();
            let placed = panel.controls.placed();
            let tab_owner = c.entity().downgrade();
            let report_identity = active.identity;
            let reading_output = panel.controls.reading_output();
            let page_owner = c.entity().downgrade();
            let summary = active.summary.as_ref().filter(|_| {
                !reading_output && panel.controls.section == run_results::NativeTab::Summary
            });
            let summary_focus: Vec<_> = summary
                .into_iter()
                .flat_map(|summary| summary.steps.iter())
                .filter(|step| self.run_summary_reveal_bounds(&step.id, window).is_some())
                .map(|step| step.focus.clone())
                .collect();
            let summary_view = summary.map(|summary| {
                (
                    summary.view(self, report_identity, window, c),
                    summary_focus.clone(),
                )
            });
            let export = panel
                .controls
                .export_page()
                .filter(|_| !active.requested_stop && panel.current(self))
                .map(|page| {
                    let owner = c.entity().downgrade();
                    let report = Arc::clone(report);
                    result_export::Toolbar {
                        busy: self.result_export.active.is_some(),
                        feedback: self
                            .result_export
                            .feedback_for((report_identity, page.output)),
                        on_action: Rc::new(move |action, painted, w, c| {
                            let _ = owner.update(c, |s, c| {
                                if !w.is_window_active()
                                    || !painted.is_rendered(w)
                                    || !s.in_memory.as_ref().is_some_and(|panel| {
                                        panel.current(s)
                                            && !panel.compact(w)
                                            && panel.controls.export_page().as_ref() == Some(&page)
                                            && panel.active.as_ref().is_some_and(|active| {
                                                !active.requested_stop
                                                    && active.report.as_ref().is_some_and(
                                                        |current| Arc::ptr_eq(current, &report),
                                                    )
                                            })
                                    })
                                {
                                    return;
                                }
                                let Value::Table(table) = &report.outputs[page.output].1 else {
                                    return;
                                };
                                match action {
                                    result_export::Action::Save => {
                                        let source = (report_identity, page.output);
                                        s.save_result(Arc::clone(&report), source, w, c)
                                    }
                                    result_export::Action::Cancel => s.cancel_result_save(c),
                                    result_export::Action::Copy => {
                                        s.copy_result_page(table, &page, report_identity, c)
                                    }
                                }
                            });
                        }),
                    }
                });
            let report_view = run_results::render_native_report(
                run_results::NativeReport {
                    identity: active.identity,
                    report,
                    stop: if active.requested_stop {
                        StopProgress::Requested
                    } else {
                        StopProgress::Unrequested
                    },
                    outputs_visible: !active.requested_stop && panel.pin.matches(self),
                    log_visible: panel.pin.matches(self),
                    sent_inputs: &active.sent_inputs,
                    inputs_visible: !active.requested_stop
                        && !active.disconnected
                        && panel.pin.matches(self),
                    history: run_results::RunHistory::current(
                        &self.in_memory_history,
                        &self.document_session,
                    ),
                    variables: self
                        .document
                        .editable()
                        .expect("current run draft")
                        .document()
                        .variables(),
                    titles: active
                        .summary
                        .as_ref()
                        .map(run_summary::Summary::titles)
                        .unwrap_or_default(),
                    loop_failure: active
                        .summary
                        .as_ref()
                        .and_then(|summary| summary.loop_failure(report, l)),
                    inline_back: f32::from(window_frame::screen_size(window).width) >= 620.,
                    export,
                    on_page: Rc::new(move |step, painted, w, c| {
                        let _ = page_owner.update(c, |s, c| {
                            s.invoke_in_memory_page(report_identity, step, painted, w, c)
                        });
                    }),
                },
                &panel.controls,
                (l, theme),
                summary_view,
                f32::from(window_frame::screen_size(window).width) > 1100.,
                move |w, c| {
                    let _ =
                        owner.update(c, |s, c| s.invoke_in_memory_back(&painted_back, true, w, c));
                },
                move |section, painted, w, c| {
                    let _ = tab_owner.update(c, |s, c| {
                        s.invoke_in_memory_tab(report_identity, section, painted, w, c)
                    });
                },
            );
            return self.in_memory_dock_host(
                window,
                c,
                panel,
                report_view.into_any_element(),
                DockNavigation {
                    order: if reading_output {
                        panel.controls.reader_order()
                    } else {
                        vec![tab, reading]
                            .into_iter()
                            .chain(summary_focus)
                            .chain(placed.iter().map(|place| place.focus.clone()))
                            .collect()
                    }
                    .into_iter()
                    .chain(Some(back))
                    .collect(),
                    additional_focus: all_tabs.to_vec(),
                    rows: None,
                    placed: Some((panel.controls.scroll.clone(), placed)),
                },
                None,
            );
        }
        let active = panel.active.as_ref();
        let action = if active.is_some() {
            &panel.stop
        } else {
            &panel.launch
        };
        let action_label = if active.is_some() {
            msg("Stop", "Dừng")
        } else {
            msg("Run", "Chạy")
        };
        let info = if panel.unsupported_inputs {
            msg(
                "Use up to 256 referenced inputs of type Text, Boolean, Integer or Date.",
                "Dùng tối đa 256 đầu vào được tham chiếu thuộc kiểu Text, Boolean, Integer hoặc Date.",
            )
        } else if active.is_some_and(|a| a.disconnected) {
            msg(
                "No final report was received",
                "Chưa nhận được kết quả cuối",
            )
        } else if active.is_some_and(|a| a.requested_stop) {
            msg("Stop requested", "Đã yêu cầu dừng")
        } else if active.is_some() {
            msg(
                "Checking the workflow, then running it",
                "Đang kiểm tra rồi chạy quy trình",
            )
        } else {
            // The dock heading already says that values stay in this run.
            ""
        };
        let input_focus: Vec<_> = panel
            .inputs
            .iter()
            .map(|input| input.field.focus_handle(c))
            .collect();
        let action_focus = action.clone();
        let back = panel.back.clone();
        let key_back = back.clone();
        let click_back = back.clone();
        let click_action = action.clone();
        let stopping = active.is_some();
        let enabled = !panel.unsupported_inputs
            && active.is_none_or(|a| !a.requested_stop && !a.disconnected);
        let setup_history =
            run_results::RunHistory::current(&self.in_memory_history, &self.document_session)
                .filter(|_| active.is_none());
        let history_focus = panel.setup_history_focus.clone();
        let history_scroll = panel.setup_scroll.clone();
        // Child places in the scrolled setup: inputs, files heading, files,
        // the info line, then the history.
        let first_file = panel.inputs.len() + 1;
        let file_count = panel.files.len();
        let mut rows: Vec<_> = panel
            .files
            .controls()
            .map(|(row, focus)| (first_file + row, focus))
            .collect();
        let file_focus: Vec<_> = rows.iter().map(|(_, focus)| focus.clone()).collect();
        if setup_history.is_some() {
            let files = if file_count == 0 { 0 } else { file_count + 1 };
            rows.push((
                panel.inputs.len() + files + usize::from(!info.is_empty()),
                history_focus.clone(),
            ));
        }
        let ready_to_run = active.is_none()
            && setup_history.is_none()
            && info.is_empty()
            && panel.inputs.is_empty()
            && file_count == 0;
        // A live run has no text field, so its keys may scroll the steps.
        let live_scroll = panel.setup_scroll.clone();
        let order: Vec<_> = input_focus
            .into_iter()
            .chain(file_focus)
            .chain(setup_history.is_some().then_some(history_focus.clone()))
            .chain(enabled.then_some(action_focus.clone()))
            .chain(Some(back.clone()))
            .collect();
        let container = div()
            .id("runtime-v1-dialog")
            .debug_selector(|| "runtime-v1-dialog".into())
            .role(Role::Group)
            .aria_label(title)
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(theme.workspace))
            .rounded_b(px(metrics::CARD_RADIUS))
            .on_key_down(c.listener(move |s, e: &KeyDownEvent, w, c| {
                if e.keystroke.modifiers == Modifiers::shift() && e.keystroke.key == "f5" {
                    // Only the exact, still-rendered Stop control can request
                    // cancellation. Setup, repeats, stale and terminal visits
                    // cannot turn this shortcut into another Run or Draft Test.
                    if !e.is_held && enabled && stopping {
                        s.invoke_in_memory_action(&action_focus, true, w, c);
                    }
                } else if e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && e.keystroke.key == "escape"
                {
                    s.invoke_in_memory_back(&key_back, false, w, c);
                } else if enabled
                    && action_focus.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    s.invoke_in_memory_action(&action_focus, stopping, w, c);
                } else if key_back.is_focused(w)
                    && e.keystroke.modifiers == Modifiers::default()
                    && !e.is_held
                    && matches!(e.keystroke.key.as_str(), "enter" | "space")
                {
                    s.invoke_in_memory_back(&key_back, false, w, c);
                } else if !(stopping
                    && e.keystroke.modifiers == Modifiers::default()
                    && run_results::scroll_reading(&live_scroll, &e.keystroke.key, w))
                {
                    return;
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(
                div()
                    .id("runtime-v1-setup-aperture")
                    .debug_selector(|| "runtime-v1-setup-aperture".into())
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&panel.setup_scroll)
                    .gap_3()
                    .px_3()
                    .py_2()
                    .children(panel.inputs.iter().map(|input| {
                        let stable = input.id.as_str().to_owned();
                        let error = panel
                            .validate_inputs
                            .then(|| input.parse(c).err())
                            .flatten();
                        let selector = format!("runtime-v1-input-{stable}");
                        div()
                            .id(SharedString::from(selector.clone()))
                            .debug_selector(move || selector.clone())
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(input.name.clone()),
                                    )
                                    .child(run_rows::badge(theme, input.kind(), theme.muted))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(metrics::CAPTION))
                                            .text_color(rgb(theme.muted))
                                            .child(stable.clone()),
                                    ),
                            )
                            .child(input.field.clone())
                            .when_some(error, |row, error| {
                                let error = l.label(error);
                                row.child(
                                    div()
                                        .debug_selector(move || {
                                            format!("runtime-v1-error-{stable}")
                                        })
                                        .id(format!("run-error-{}", input.id.as_str()))
                                        .role(Role::Status)
                                        .aria_label(format!("{} · {error}", input.name))
                                        .text_color(rgb(theme.danger))
                                        .child(error),
                                )
                            })
                    }))
                    .when(file_count > 0, |body| {
                        body.child(self.run_file_heading(&panel.files, theme))
                            .children(self.run_file_rows(&panel.files, theme, c))
                    })
                    .when(!info.is_empty(), |body| {
                        body.child(div().id("runtime-v1-status").role(Role::Status).child(info))
                    })
                    .when(ready_to_run, |body| {
                        body.child(run_rows::note(
                            theme,
                            msg(
                                "Nothing to fill in. Press Run to start.",
                                "Không cần nhập gì thêm. Nhấn Chạy để bắt đầu.",
                            ),
                        ))
                    })
                    .when_some(setup_history, |body, history| {
                        body.child(
                            run_results::RunHistory::to_view(Some(history), l, theme)
                                .track_focus(&history_focus)
                                .aria_keyshortcuts("PageUp PageDown Home End")
                                .focus_visible(move |style| theme.focus_ring(style))
                                .on_key_down(move |event, w, c| {
                                    if history_focus.is_focused(w)
                                        && !event.is_held
                                        && event.keystroke.modifiers == Modifiers::default()
                                        && run_results::scroll_reading(
                                            &history_scroll,
                                            &event.keystroke.key,
                                            w,
                                        )
                                    {
                                        w.prevent_default();
                                        c.stop_propagation();
                                    }
                                }),
                        )
                    })
                    .when_some(active.filter(|_| panel.observing), |body, active| {
                        body.child(self.observed_steps(active, theme))
                    })
                    .when_some(active, |body, active| {
                        body.child(run_results::render_sent_inputs(
                            &active.sent_inputs,
                            !active.requested_stop
                                && !active.disconnected
                                && panel.pin.matches(self),
                            l,
                            theme,
                        ))
                    })
                    .when_some(
                        active.filter(|_| !panel.observing).and_then(Active::latest),
                        |body, update| {
                            let waiting = active
                                .and_then(|active| active.waiting.as_ref())
                                .map(|(node, _)| node);
                            let node = waiting.unwrap_or(&update.event.node);
                            let stable = node.as_str().to_owned();
                            let phase = match update.event.phase {
                                _ if waiting.is_some() => msg("Waiting", "Đang chờ"),
                                Phase::Started => msg("Executing", "Đang chạy"),
                                Phase::Completed => msg("Step completed", "Đã xong bước"),
                                Phase::Iteration { .. } => msg("Loop iteration", "Lượt lặp"),
                                Phase::Attempt { .. } => msg("New attempt", "Lần thử mới"),
                                Phase::Selected(_) => msg("Branch selected", "Đã chọn nhánh"),
                            };
                            let mut text = format!("{phase} · {stable}");
                            if let Some(progress) = panel.loop_progress(self, node) {
                                text.push_str(" · ");
                                text.push_str(&progress);
                            }
                            body.child(
                                div()
                                    .id("runtime-v1-current-step")
                                    .debug_selector(|| "runtime-v1-current-step".into())
                                    .role(Role::Status)
                                    .aria_label(text.clone())
                                    .child(text),
                            )
                        },
                    )
                    .when_some(panel.time_left(self), |body, left| {
                        body.child(
                            div()
                                .id("runtime-v1-time-left")
                                .debug_selector(|| "runtime-v1-time-left".into())
                                .role(Role::Label)
                                .aria_label(left.clone())
                                .child(left),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .flex()
                    .gap_2()
                    .justify_end()
                    .children(self.live_reveal_control(
                        panel,
                        f32::from(window_frame::screen_size(window).width) >= 700.,
                        theme,
                        c,
                    ))
                    .children(self.observer_toggle(panel, theme, c))
                    .child(
                        button(theme, (ElementId::from(&back), "runtime-v1-back"))
                            .track_focus(&back)
                            .px_3()
                            .child(msg("Back", "Quay lại"))
                            .on_click(c.listener(move |s, _, w, c| {
                                s.invoke_in_memory_back(&click_back, false, w, c)
                            })),
                    )
                    .when(enabled, |bar| {
                        bar.child(
                            button_base(theme, (ElementId::from(action), "runtime-v1-submit"))
                                .debug_selector(|| "runtime-v1-submit".into())
                                .track_focus(action)
                                .px_3()
                                .when(stopping, |control| {
                                    control
                                        .aria_keyshortcuts("Shift+F5")
                                        .tooltip(super::commands::tip(
                                            theme,
                                            msg("Stop · Shift+F5", "Dừng · Shift+F5"),
                                        ))
                                        .border_1()
                                        .border_color(rgb(theme.danger))
                                        .text_color(rgb(theme.danger))
                                        .hover(move |style| style.bg(rgb(theme.hover)))
                                })
                                .when(!stopping, |control| {
                                    control
                                        .bg(rgb(theme.run))
                                        .text_color(rgb(theme.on_run))
                                        .hover(move |style| style.bg(rgb(theme.run_hover)))
                                        .child(Icon::Start.glyph(theme.on_run))
                                })
                                .child(action_label)
                                .on_click(c.listener(move |s, _, w, c| {
                                    s.invoke_in_memory_action(&click_action, stopping, w, c)
                                })),
                        )
                    }),
            );
        self.in_memory_dock_host(
            window,
            c,
            panel,
            container.into_any_element(),
            DockNavigation {
                rows: Some((panel.setup_scroll.clone(), rows)),
                ..DockNavigation::new(order)
            },
            Some((panel.setup_scroll.clone(), panel.inputs.len())),
        )
    }
}

#[cfg(test)]
struct RunDockThemeProbe {
    upper: Rc<std::cell::Cell<Option<gpui::Hsla>>>,
    dock: Rc<std::cell::Cell<Option<gpui::Hsla>>>,
    expected: std::cell::Cell<gpui::Hsla>,
    dark: std::cell::Cell<bool>,
    counts: std::cell::Cell<[usize; 2]>,
}
#[cfg(test)]
impl gpui::Global for RunDockThemeProbe {}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{
        Bindings, Command, EditorSession, Input, InsertionSlot, Variable, WorkflowDocument,
        workflow::WorkflowDraft,
    };

    include!("in_memory_run_refusal_test.rs");
    include!("in_memory_run_typed_test.rs");
    include!("loop_run_test.rs");
    include!("try_run_test.rs");
    include!("review2_run_test.rs");
    include!("review3_run_test.rs");
    include!("review7_run_test.rs");
    include!("review_l1_run_test.rs");
    include!("log_and_wait_run_test.rs");
    include!("in_memory_run_reader_test.rs");
    include!("result_export_mounted_test.rs");
    include!("review10_export_mounted_test.rs");
    include!("in_memory_run_observer_test.rs");
    include!("run_files_test.rs");

    /// Run setup without starting, which the user's Run skips when the
    /// workflow asks for nothing. Tests set the hooks of a run in it.
    fn open_run_setup(studio: &Entity<Studio>, test: &mut VisualTestContext) {
        studio.update_in(test, |s, w, c| s.open_in_memory(None, w, c));
    }

    #[gpui::test]
    fn r4_live_observed_reveal_preserves_selection_zoom_and_rejects_retired_event(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |v: &str| Id::new(v).unwrap();
        let draw = |test: &mut VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for locale in [Locale::En, Locale::Vi] {
            let vars = (0..8)
                .map(|i| Variable {
                    id: id(&format!("value_{i}")),
                    name: format!("Result {i}"),
                    ty: Scalar::Text,
                    scope: Scope::Output,
                })
                .collect();
            let doc = WorkflowDocument::with_variables(id("reveal_live"), 0, vec![], vars).unwrap();
            let mut authored = WorkflowDraft::new("Real observations", EditorSession::new(doc));
            let mut left = None;
            for i in 0..8 {
                let node = id(&format!("trim_{i}"));
                let doc = authored.editor().document();
                let slot = InsertionSlot {
                    workflow: doc.id().clone(),
                    revision: doc.revision(),
                    scope: vec![],
                    left,
                    right: None,
                };
                let action = Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("  native observation  ".into()))]
                            .into(),
                        outputs: [("text".into(), id(&format!("value_{i}")))].into(),
                    },
                )
                .unwrap();
                authored
                    .dispatch(Command::InsertAction {
                        slot,
                        node_id: node.clone(),
                        action,
                    })
                    .unwrap();
                left = Some(node);
            }
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1280.), px(720.))
            } else {
                size(px(640.), px(480.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                let mut draft = Draft::new(authored);
                if locale == Locale::Vi {
                    draft.view = View::Steps;
                }
                draft.selected = Some(id("trim_0"));
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                    s.camera,
                )
            };
            let before = studio.read_with(test, snapshot);
            open_run_setup(&studio, test);
            draw(test);
            let (hold, limit) = studio.read_with(test, |s, _| {
                let p = s.in_memory.as_ref().unwrap();
                (
                    p.hold_terminal_delivery.clone(),
                    p.observation_batch_limit.clone(),
                )
            });
            hold.set(true);
            limit.set(1);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            draw(test);
            studio.update_in(test, |s, w, _| {
                s.scroll.set_offset(Point::default());
                w.refresh();
            });
            draw(test);
            let start = studio.read_with(test, |s, _| s.scroll.offset());
            let receipt =
                |s: &Studio, _: &App| s.in_memory.as_ref().and_then(|p| s.live_reveal_receipt(p));
            for _ in 0..12 {
                if studio.read_with(test, receipt).is_some() {
                    break;
                }
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
            }
            let retired = studio
                .read_with(test, receipt)
                .expect("first real observed event");
            assert_eq!(retired.node, id("trim_0"));
            limit.set(16);
            for _ in 0..16 {
                if studio
                    .read_with(test, receipt)
                    .is_some_and(|r| r.node == id("trim_7") && r.ordinal == 15)
                {
                    break;
                }
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
            }
            let latest = studio
                .read_with(test, receipt)
                .expect("latest real observation");
            assert_eq!((latest.node.clone(), latest.ordinal), (id("trim_7"), 15));
            let target = |s: &Studio| {
                (
                    s.canvas_controls
                        .borrow()
                        .get("node-trim_7")
                        .unwrap()
                        .bounds
                        .get(),
                    s.scroll.bounds(),
                )
            };
            studio.update_in(test, |s, w, c| {
                let (node, aperture) = target(s);
                assert!(
                    node.bottom() > aperture.bottom(),
                    "actual last observed node must be outside initial aperture"
                );
                assert_eq!(s.scroll.offset(), start, "no automatic follow from trace");
                s.reveal_live_observation(&retired, w, c);
                assert_eq!(
                    s.scroll.offset(),
                    start,
                    "retired event cannot pan a newer trace"
                );
            });
            let show = test
                .debug_bounds("runtime-v1-reveal-observed")
                .expect("actual live reveal");
            if locale == Locale::En {
                test.simulate_click(show.center(), Default::default());
            } else {
                // Existing dock Stop, Back, toolbar Stop, then explicit reveal.
                test.simulate_keystrokes("tab tab tab");
                draw(test);
                test.update(|w, _| assert!(latest.focus.is_focused(w)));
                test.simulate_keystrokes("enter");
            }
            draw(test);
            let moved = studio.read_with(test, |s, c| {
                let (node, aperture) = target(s);
                assert!(
                    node.intersects(&aperture),
                    "actual latest node enters measured viewport"
                );
                assert_ne!(s.scroll.offset(), start);
                assert!(
                    snapshot(s, c) == before,
                    "workflow, Undo, selection and Camera are unchanged"
                );
                s.scroll.offset()
            });
            studio.update_in(test, |s, w, c| {
                assert!(
                    snapshot(s, c) == before,
                    "workflow, Undo, selection and Camera are unchanged"
                );
                s.reveal_live_observation(&latest, w, c);
                assert_eq!(
                    s.scroll.offset(),
                    moved,
                    "already visible node needs no repeat pan"
                );
            });
            // A card behind the buttons of the canvas isn't visible.
            studio.update_in(test, |s, w, _| {
                let (node, _) = target(s);
                let behind = s.clear_view().bottom() - node.bottom() + px(20.);
                s.scroll.set_offset(moved + point(px(0.), behind));
                w.refresh();
            });
            draw(test);
            if studio.read_with(test, |s, _| s.clear_view() != s.scroll.bounds()) {
                studio.update_in(test, |s, w, c| s.reveal_live_observation(&latest, w, c));
                draw(test);
                studio.read_with(test, |s, _| {
                    let (node, clear) = (target(s).0, s.clear_view());
                    assert!(node.bottom() <= clear.bottom(), "{node:?} {clear:?}");
                });
            } else {
                assert_eq!(locale, Locale::Vi, "the flowchart has its buttons");
            }
            hold.set(false);
            for _ in 0..12 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-reading").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("runtime-v1-reveal-observed").is_none());
            studio.update_in(test, |s, w, c| {
                let offset = s.scroll.offset();
                s.reveal_live_observation(&latest, w, c);
                assert_eq!(s.scroll.offset(), offset);
                assert!(
                    snapshot(s, c) == before,
                    "workflow, Undo, selection and Camera are unchanged"
                );
            });
        }
    }

    #[gpui::test]
    fn r4_terminal_designer_marks_share_actual_summary_branch_and_failure(
        app: &mut TestAppContext,
    ) {
        use run_summary::TerminalMark as Mark;
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |v: &str| Id::new(v).unwrap();
        let draw = |test: &mut VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for (locale, fail) in [(Locale::En, false), (Locale::Vi, true)] {
            let trim = |node: &str, out: &str| Node::Action {
                id: id(node),
                action: Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("  value  ".into()))].into(),
                        outputs: [("text".into(), id(out))].into(),
                    },
                )
                .unwrap(),
            };
            let last = if fail {
                Node::Action {
                    id: id("last"),
                    action: Action::catalog(
                        "text.replace",
                        1,
                        Bindings {
                            inputs: [
                                ("text".into(), Input::Text("aaaa".into())),
                                ("from".into(), Input::Text("a".into())),
                                ("to".into(), Input::Text("x".repeat(4096))),
                            ]
                            .into(),
                            outputs: [("text".into(), id("last_value"))].into(),
                        },
                    )
                    .unwrap(),
                }
            } else {
                trim("last", "last_value")
            };
            let vars = ["first_value", "last_value", "never_value", "after_value"]
                .into_iter()
                .map(|v| Variable {
                    id: id(v),
                    name: v.into(),
                    ty: Scalar::Text,
                    scope: Scope::Output,
                })
                .collect();
            let doc = WorkflowDocument::with_variables(
                id("branch_marks"),
                8,
                vec![
                    Node::If {
                        id: id("condition"),
                        condition: true,
                        then_body: vec![trim("first", "first_value"), last],
                        else_body: vec![trim("never", "never_value")],
                    },
                    trim("after", "after_value"),
                ],
                vars,
            )
            .unwrap();
            let authored = WorkflowDraft::new("Actual branch marks", EditorSession::new(doc));
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if fail {
                size(px(1024.), px(768.))
            } else {
                size(px(1440.), px(900.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(fail, c);
                let mut draft = Draft::new(authored);
                if fail {
                    draft.view = View::Steps;
                }
                draft.selected = Some(id("condition"));
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                )
            };
            let before = studio.read_with(test, snapshot);
            assert!(test.debug_bounds("r4-run-terminal-mark-first").is_none());
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            for _ in 0..16 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-reading").is_some() {
                    break;
                }
            }
            let layout = test.debug_bounds("run-summary-layout").unwrap();
            if fail {
                let diagnostic = test.debug_bounds("run-results-diagnostic").unwrap();
                assert!(diagnostic.bottom() <= layout.top());
                assert!(test.debug_bounds("run-results-success-receipt").is_none());
            } else {
                let receipt = test.debug_bounds("run-results-success-receipt").unwrap();
                assert!(layout.bottom() <= receipt.top());
                assert!(test.debug_bounds("run-results-diagnostic").is_none());
            }
            studio.read_with(test, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                let report = active.report.as_ref().unwrap();
                let summary = active.summary.as_ref().unwrap();
                assert_eq!(
                    report.terminal,
                    if fail {
                        runtime_v1::Terminal::Failed(runtime_v1::Failure::Limit)
                    } else {
                        runtime_v1::Terminal::Succeeded
                    }
                );
                assert!(
                    report
                        .events
                        .iter()
                        .any(|event| event.node == id("condition")
                            && event.phase == Phase::Selected(lensweft_editor::Branch::Then))
                );
                assert!(!report.events.iter().any(|event| event.node == id("never")));
                if fail {
                    assert!(report.outputs.is_empty());
                    let last = report.events.last().unwrap();
                    assert_eq!(last.node, id("last"));
                    assert_eq!(last.phase, Phase::Started);
                }
                for (node, mark) in [
                    ("first", Some(Mark::Completed)),
                    (
                        "last",
                        Some(if fail { Mark::Failed } else { Mark::Completed }),
                    ),
                    ("never", Some(Mark::NotTaken)),
                    ("condition", if fail { None } else { Some(Mark::Completed) }),
                    ("after", if fail { None } else { Some(Mark::Completed) }),
                ] {
                    assert_eq!(summary.terminal_mark(&id(node)), mark);
                    assert_eq!(s.run_terminal_mark(&id(node)), mark);
                }
            });
            for (terminal, live) in [
                ("r4-run-terminal-mark-first", "r4-run-node-mark-first"),
                ("r4-run-terminal-mark-last", "r4-run-node-mark-last"),
                ("r4-run-terminal-mark-never", "r4-run-node-mark-never"),
            ] {
                assert!(test.debug_bounds(terminal).is_some());
                assert!(test.debug_bounds(live).is_none());
            }
            assert_eq!(
                test.debug_bounds("r4-run-terminal-mark-condition")
                    .is_some(),
                !fail
            );
            assert_eq!(
                test.debug_bounds("r4-run-terminal-mark-after").is_some(),
                !fail
            );
            let show = |test: &mut VisualTestContext, view| {
                studio.update(test, |s, c| {
                    s.document.editable_mut().unwrap().view = view;
                    c.notify();
                });
                draw(test);
            };
            let shown = studio.read_with(test, |s, _| s.document.editable().unwrap().view);
            show(test, View::Flowchart);
            // Only the card where the run ended has a frame.
            for (step, framed) in [
                ("flowchart-ended-first", false),
                ("flowchart-ended-last", fail),
                ("flowchart-ended-never", false),
                ("flowchart-ended-after", false),
            ] {
                assert_eq!(test.debug_bounds(step).is_some(), framed, "{step}");
            }
            for step in ["first", "last"] {
                let mark = format!("r4-run-terminal-mark-{step}").leak();
                let mark = test.debug_bounds(mark).unwrap();
                let title = format!("flowchart-title-{step}").leak();
                assert!(!mark.intersects(&test.debug_bounds(title).unwrap()));
                // The word of the mark, although a cover takes the pointer.
                test.simulate_mouse_move(mark.center(), None, Default::default());
                test.executor().advance_clock(Duration::from_millis(600));
                draw(test);
                let word = if fail && step == "last" {
                    Mark::Failed
                } else {
                    Mark::Completed
                };
                let word = word.label(locale);
                let tree = test.update(|w, _| w.debug_a11y_tree_json().unwrap());
                let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
                assert!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["role"] == "Tooltip" && node["aria"]["label"] == word
                    }),
                    "{step}: {word}"
                );
            }
            show(test, shown);
            test.update(|w, _| {
                let ax = w.debug_a11y_tree_json().unwrap();
                assert!(ax.contains(Mark::Completed.label(locale)));
                assert!(ax.contains(Mark::NotTaken.label(locale)));
                if fail {
                    assert!(ax.contains(Mark::Failed.label(locale)));
                }
            });
            if fail {
                // Canvas keys on a tool tab edit nothing.
                for tool in [
                    "run-dock-tool-run",
                    "run-dock-tool-data-lens",
                    "run-dock-tool-problems",
                ] {
                    let at = test.debug_bounds(tool).unwrap().center();
                    test.simulate_click(at, Modifiers::default());
                    draw(test);
                    for key in ["delete", "alt-down", "a"] {
                        test.simulate_keystrokes(key);
                        draw(test);
                        test.update(|_, c| {
                            let s = studio.read(c);
                            assert!(s.in_memory.is_some() && s.picker.is_none(), "{tool} {key}");
                            assert_eq!(snapshot(s, c), before, "{tool} {key}");
                        });
                    }
                }
                // The failed step's problem leads to its card and edits nothing.
                let tool = test.debug_bounds("run-dock-tool-problems").unwrap();
                test.simulate_click(tool.center(), Modifiers::default());
                draw(test);
                assert!(test.debug_bounds("run-problem-0").unwrap().size.height >= px(24.));
                let shown = |s: &Studio| {
                    let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                    active.summary.as_ref().unwrap().revealed.clone()
                };
                assert!(studio.read_with(test, |s, _| shown(s)).is_none());
                test.simulate_keystrokes("tab tab enter");
                draw(test);
                test.update(|w, c| {
                    let s = studio.read(c);
                    assert_eq!(shown(s), Some(id("last")));
                    let card = s.run_summary_reveal_bounds(&id("last"), w).unwrap();
                    assert!(card.intersects(&s.scroll.bounds()));
                    let ax = w.debug_a11y_tree_json().unwrap();
                    assert!(ax.contains("Hiện trong trình thiết kế"));
                    assert_eq!(snapshot(s, c), before);
                });
                // A control from another run is refused.
                studio.update_in(test, |s, w, c| {
                    let panel = s.in_memory.as_mut().unwrap();
                    let active = panel.active.as_mut().unwrap();
                    active.summary.as_mut().unwrap().revealed = None;
                    let mut other = active.identity;
                    other.run = other.run.checked_add(1).unwrap();
                    s.reveal_run_problem(other, 0, &id("last"), w, c);
                    assert!(shown(s).is_none());
                });
                let row = test.debug_bounds("run-problem-0").unwrap();
                test.simulate_click(row.center(), Modifiers::default());
                draw(test);
                assert_eq!(studio.read_with(test, |s, _| shown(s)), Some(id("last")));
                test.simulate_keystrokes("escape");
                draw(test);
            }
            let debug = test.debug_bounds("run-dock-debugger").unwrap().center();
            test.simulate_click(debug, Modifiers::default());
            draw(test);
            assert!(
                test.debug_bounds("run-debug-unavailable-controls")
                    .is_some()
            );
            assert!(test.debug_bounds("run-trace-event-1").is_some());
            if !fail {
                assert!(test.debug_bounds("run-trace-event-9").is_some());
            }
            for selector in [
                "run-debug-pause",
                "run-debug-step-over",
                "run-debug-step-into",
                "run-debug-step-out",
                "run-debug-run-to-cursor",
            ] {
                let bounds = test.debug_bounds(selector).unwrap();
                assert!(bounds.size.height >= px(24.));
            }
            test.update(|w, c| {
                let ax = w.debug_a11y_tree_json().unwrap();
                assert!(ax.contains(locale.label(Msg::Source(
                    "Not available in this version",
                    "Chưa có ở phiên bản này"
                ))));
                assert_eq!(snapshot(studio.read(c), c), before);
            });
            test.simulate_keystrokes("tab end");
            draw(test);
            test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                assert!(panel.controls.reading.is_focused(w));
                assert!(panel.controls.scroll.offset().y < px(0.));
            });
            let debug_offset = studio.read_with(test, |s, _| {
                s.in_memory.as_ref().unwrap().controls.scroll.offset()
            });
            let identity = studio.read_with(test, |s, _| {
                s.in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .identity
            });
            let hist = test.debug_bounds("run-dock-history").unwrap().center();
            test.simulate_click(hist, Modifiers::default());
            draw(test);
            assert!(
                test.debug_bounds("run-debug-unavailable-controls")
                    .is_none()
            );
            if !fail {
                assert!(test.debug_bounds("run-trace-event-1").is_none());
                assert!(test.debug_bounds("run-trace-event-2").is_some());
                assert!(test.debug_bounds("run-trace-event-9").is_some());
            }
            test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(panel.controls.scroll.offset().y, px(0.));
                assert!(
                    panel
                        .controls
                        .tab_focus(run_results::NativeTab::History)
                        .is_focused(w)
                );
            });
            let debug = test.debug_bounds("run-dock-debugger").unwrap().center();
            test.simulate_click(debug, Modifiers::default());
            draw(test);
            test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(panel.active.as_ref().unwrap().identity, identity);
                assert_eq!(panel.controls.scroll.offset(), debug_offset);
                assert!(
                    panel
                        .controls
                        .tab_focus(run_results::NativeTab::Debugger)
                        .is_focused(w)
                );
            });
            test.simulate_keystrokes("tab pageup");
            draw(test);
            test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                assert!(panel.controls.reading.is_focused(w));
                assert!(panel.controls.scroll.offset().y > debug_offset.y);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("r4-run-terminal-mark-first").is_none());
            assert!(studio.read_with(test, |s, _| s.run_terminal_mark(&id("last")).is_none()));
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }

    #[gpui::test]
    fn studio_runtime_v1_runs_real_editor_authored_trim_then_replace_without_mutation(
        app: &mut TestAppContext,
    ) {
        runtime_dock_journey(app, false, false, false, false, false);
    }

    #[gpui::test]
    fn r4_terminal_dock_toolbar_and_stop_use_one_current_run_visit(app: &mut TestAppContext) {
        runtime_dock_journey(app, true, false, false, false, false);
    }

    #[gpui::test]
    fn r4_actual_latest_observation_marks_exact_designer_node(app: &mut TestAppContext) {
        runtime_dock_journey(app, true, true, false, false, false);
    }

    #[gpui::test]
    fn r4_toolbar_stop_same_visit_pointer_and_keyboard(app: &mut TestAppContext) {
        runtime_dock_journey(app, true, false, true, false, false);
    }
    #[gpui::test]
    fn r4_toolbar_status_reopens_exact_collapsed_run_visit(app: &mut TestAppContext) {
        runtime_dock_journey(app, false, false, false, true, false);
    }
    #[gpui::test]
    fn r4_native_run_dock_inherits_actual_light_dark_studio_text_and_measured_height(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            c.set_global(RunDockThemeProbe {
                upper: Rc::new(std::cell::Cell::new(None)),
                dock: Rc::new(std::cell::Cell::new(None)),
                expected: std::cell::Cell::new(rgb(Theme::LIGHT.ink).into()),
                dark: std::cell::Cell::new(false),
                counts: std::cell::Cell::new([0, 0]),
            })
        });
        // Existing real editor-authored workflow, held real terminal delivery,
        // active Stop/terminal/reopened visits and compact result phases. The
        // new assertions read actual mounted inherited text style.
        runtime_dock_journey(app, true, false, false, false, false);
        app.update(|c| {
            let counts = c.global::<RunDockThemeProbe>().counts.get();
            assert!(
                counts[0] >= 3 && counts[1] >= 3,
                "both actual mounted palettes were observed"
            );
        });
    }

    #[gpui::test]
    fn r4_terminal_workbench_reuses_actual_panels_and_return_retires_values_before_edit(
        app: &mut TestAppContext,
    ) {
        runtime_dock_journey(app, false, false, false, false, true);
    }

    fn runtime_dock_journey(
        app: &mut TestAppContext,
        shortcut: bool,
        marks: bool,
        toolbar_stop: bool,
        chip: bool,
        terminal_host: bool,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |text: &str| Id::new(text).unwrap();
        let snapshot = |s: &Studio, _: &App| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.is_dirty(),
            )
        };
        let draw = |test: &mut VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                if let Some(probe) = c.try_global::<RunDockThemeProbe>() {
                    probe.upper.set(None);
                    probe.dock.set(None);
                }
                w.refresh();
                w.draw(c).clear(c);
                if let Some(probe) = c.try_global::<RunDockThemeProbe>()
                    && (probe.upper.get().is_some() || probe.dock.get().is_some())
                {
                    assert_eq!(
                        probe.upper.get(),
                        Some(probe.expected.get()),
                        "mounted upper Designer must inherit canonical text ink"
                    );
                    assert_eq!(
                        probe.dock.get(),
                        Some(probe.expected.get()),
                        "mounted Run dock must inherit canonical text ink"
                    );
                    let mut counts = probe.counts.get();
                    counts[usize::from(probe.dark.get())] += 1;
                    probe.counts.set(counts);
                }
            });
        };
        for locale in [Locale::En, Locale::Vi] {
            app.update(|c| {
                if let Some(probe) = c.try_global::<RunDockThemeProbe>() {
                    let dark = locale == Locale::Vi;
                    probe.dark.set(dark);
                    probe.expected.set(
                        rgb(if dark {
                            Theme::DARK.ink
                        } else {
                            Theme::LIGHT.ink
                        })
                        .into(),
                    );
                }
            });
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(1024.), px(768.))
            });
            test.simulate_accessibility_activation();
            let output = |key| Variable {
                id: id(key),
                name: "Order label".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            };
            let doc = WorkflowDocument::with_variables(
                id("order_labels"),
                7,
                vec![],
                vec![output("normalized_label"), output("trimmed_label")],
            )
            .unwrap();
            // The fixture authors both steps through incumbent Editor commands,
            // not a hand-written workflow wire or a synthetic result.
            let mut authored = WorkflowDraft::new("Order labels", EditorSession::new(doc));
            for (node, left, name, fields, result) in [
                (
                    "trim_order",
                    None,
                    "text.trim",
                    vec![(
                        "text".to_owned(),
                        Input::Text("  Đơn/2026/08\u{2003}".into()),
                    )],
                    "trimmed_label",
                ),
                (
                    "replace_order",
                    Some("trim_order"),
                    "text.replace",
                    vec![
                        ("text".to_owned(), Input::Variable(id("trimmed_label"))),
                        ("from".to_owned(), Input::Text("/".into())),
                        ("to".to_owned(), Input::Text("-".into())),
                    ],
                    "normalized_label",
                ),
            ] {
                let doc = authored.editor().document();
                let slot = InsertionSlot {
                    workflow: doc.id().clone(),
                    revision: doc.revision(),
                    scope: vec![],
                    left: left.map(id),
                    right: None,
                };
                let action = Action::catalog(
                    name,
                    1,
                    Bindings {
                        inputs: fields.into_iter().collect(),
                        outputs: [("text".into(), id(result))].into(),
                    },
                )
                .unwrap();
                authored
                    .dispatch(Command::InsertAction {
                        slot,
                        node_id: id(node),
                        action,
                    })
                    .unwrap();
            }
            let wire = authored.to_bytes().unwrap();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                let mut draft = Draft::new(authored);
                if marks && locale == Locale::Vi {
                    draft.view = View::Steps;
                }
                draft.selected = Some(id("trim_order"));
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            let before = studio.read_with(test, snapshot);
            assert_eq!(before.0, wire);
            open_run_setup(&studio, test);
            draw(test);
            let (old_launch, old_back) = studio.read_with(test, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                (panel.launch.clone(), panel.back.clone())
            });
            if shortcut {
                assert!(test.debug_bounds("runtime-v1-phase").is_some());
                test.simulate_keystrokes("shift-f5");
                draw(test);
                let hold = studio.read_with(test, |s, _| {
                    let panel = s.in_memory.as_ref().unwrap();
                    assert_eq!(panel.execution_status(s), Some(ExecutionStatus::Setup));
                    assert!(panel.active.is_none());
                    panel.hold_terminal_delivery.clone()
                });
                assert!(test.debug_bounds("runtime-v1-run-dock").is_some());
                assert!(test.debug_bounds("designer-runtime-status").is_some());
                assert!(test.debug_bounds("runtime-v1-run").is_some());
                hold.set(true);
                let limit = studio.read_with(test, |s, _| {
                    s.in_memory
                        .as_ref()
                        .unwrap()
                        .observation_batch_limit
                        .clone()
                });
                if marks {
                    limit.set(1);
                    assert!(test.debug_bounds("r4-run-node-mark-trim_order").is_none());
                }
                let submit = test.debug_bounds("runtime-v1-submit").unwrap();
                test.simulate_click(submit.center(), Modifiers::default());
                if marks {
                    for _ in 0..12 {
                        draw(test);
                        if studio.read_with(test, |s, _| {
                            s.run_observation_mark(&id("trim_order"))
                                == Some(NodeObservationMark(Phase::Started))
                        }) {
                            break;
                        }
                        test.executor().advance_clock(Duration::from_millis(20));
                    }
                    studio.read_with(test, |s, _| {
                        assert_eq!(
                            s.run_observation_mark(&id("trim_order")),
                            Some(NodeObservationMark(Phase::Started))
                        );
                        assert!(s.run_observation_mark(&id("replace_order")).is_none());
                    });
                    assert!(test.debug_bounds("r4-run-node-mark-trim_order").is_some());
                    assert!(
                        test.debug_bounds("r4-run-node-mark-replace_order")
                            .is_none()
                    );
                    limit.set(16);
                }
                for _ in 0..12 {
                    test.executor().advance_clock(Duration::from_millis(20));
                    draw(test);
                    if studio.read_with(test, |s, _| {
                        s.in_memory
                            .as_ref()
                            .unwrap()
                            .active
                            .as_ref()
                            .unwrap()
                            .latest()
                            .is_some_and(|u| {
                                u.event.node == id("replace_order")
                                    && u.event.phase == Phase::Completed
                            })
                    }) {
                        break;
                    }
                }
                assert_eq!(
                    studio.read_with(test, |s, _| s
                        .in_memory
                        .as_ref()
                        .unwrap()
                        .execution_status(s)),
                    Some(ExecutionStatus::AwaitingReport)
                );
                test.update(|w, _| {
                    assert!(
                        w.debug_a11y_tree_json()
                            .unwrap()
                            .contains(ExecutionStatus::AwaitingReport.label(locale))
                    )
                });
                if marks {
                    studio.read_with(test, |s, _| {
                        assert_eq!(
                            s.run_observation_mark(&id("replace_order")),
                            Some(NodeObservationMark(Phase::Completed))
                        );
                        assert!(s.run_observation_mark(&id("trim_order")).is_none());
                    });
                    assert!(
                        test.debug_bounds("r4-run-node-mark-replace_order")
                            .is_some()
                    );
                    assert!(test.debug_bounds("r4-run-node-mark-trim_order").is_none());
                    test.update(|w, _| {
                        assert!(
                            w.debug_a11y_tree_json()
                                .unwrap()
                                .contains(NodeObservationMark(Phase::Completed).label(locale))
                        )
                    });
                }
                let old_stop = studio.read_with(test, |s, _| {
                    let p = s.in_memory.as_ref().unwrap();
                    (p.active.as_ref().unwrap().identity, p.stop.clone())
                });
                if toolbar_stop {
                    let toolbar = test.debug_bounds("studio-document-titlebar").unwrap();
                    let stop = test.debug_bounds("runtime-v1-toolbar-stop").unwrap();
                    assert!(
                        toolbar.contains(&stop.center())
                            && stop.size.width == px(EXECUTION_SLOT_WIDTH)
                    );
                    assert!(test.debug_bounds("runtime-v1-run").is_none());
                    if locale == Locale::En {
                        test.simulate_click(stop.center(), Modifiers::default());
                    } else {
                        test.simulate_keystrokes("tab tab");
                        draw(test);
                        test.update(|w, c| {
                            assert!(studio.read(c).runtime_run_trigger.is_focused(w))
                        });
                        test.simulate_keystrokes("enter");
                    }
                } else {
                    test.simulate_keystrokes("shift-f5 shift-f5");
                }
                draw(test);
                if toolbar_stop {
                    assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_none());
                    assert!(test.debug_bounds("runtime-v1-toolbar-stopping").is_some());
                    studio.update_in(test, |s, w, c| {
                        s.invoke_toolbar_stop(old_stop.0, &old_stop.1, w, c);
                        assert!(
                            s.in_memory
                                .as_ref()
                                .unwrap()
                                .active
                                .as_ref()
                                .unwrap()
                                .requested_stop
                        );
                    });
                }
                assert_eq!(
                    studio.read_with(test, |s, _| s
                        .in_memory
                        .as_ref()
                        .unwrap()
                        .execution_status(s)),
                    Some(ExecutionStatus::Stopping)
                );
                hold.set(false);
                for _ in 0..12 {
                    test.executor().advance_clock(Duration::from_millis(20));
                    draw(test);
                    if test.debug_bounds("run-results-reading").is_some() {
                        break;
                    }
                }
                assert_eq!(
                    studio.read_with(test, |s, _| s
                        .in_memory
                        .as_ref()
                        .unwrap()
                        .execution_status(s)),
                    Some(ExecutionStatus::Withheld)
                );
                assert!(test.debug_bounds("designer-runtime-status").is_some());
                assert!(test.debug_bounds("runtime-v1-run").is_some());
                if marks {
                    assert!(
                        test.debug_bounds("r4-run-node-mark-replace_order")
                            .is_none()
                    );
                    assert!(studio.read_with(test, |s, _| {
                        s.run_observation_mark(&id("replace_order")).is_none()
                    }));
                }
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_none()
                );
                test.update(|w, _| {
                    let ax = w.debug_a11y_tree_json().unwrap();
                    assert!(ax.contains(ExecutionStatus::Withheld.label(locale)));
                });
                assert_eq!(studio.read_with(test, snapshot), before);
                test.simulate_keystrokes("shift-f5 escape");
                draw(test);
                assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
                open_run_setup(&studio, test);
                draw(test);
                if toolbar_stop {
                    studio.update_in(test, |s, w, c| {
                        s.invoke_toolbar_stop(old_stop.0, &old_stop.1, w, c);
                        assert!(s.in_memory.as_ref().unwrap().active.is_none());
                    });
                }
            }
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test
                    .debug_bounds("run-results-output-normalized_label")
                    .is_some()
                {
                    break;
                }
            }
            assert!(
                test.debug_bounds("run-results-output-trimmed_label")
                    .is_some()
            );
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            test.update(|w, c| {
                let ax = w.debug_a11y_tree_json().unwrap();
                assert!(ax.contains("Đơn-2026-08") && ax.contains("Đơn/2026/08"));
                let s = studio.read(c);
                let report = s
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .report
                    .as_ref()
                    .unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                if shortcut {
                    assert_eq!(
                        s.in_memory.as_ref().unwrap().execution_status(s),
                        Some(ExecutionStatus::Succeeded)
                    );
                    assert!(ax.contains(ExecutionStatus::Succeeded.label(locale)));
                }
                assert_eq!(
                    report
                        .events
                        .iter()
                        .map(|e| (e.node.as_str(), e.phase))
                        .collect::<Vec<_>>(),
                    [
                        ("trim_order", Phase::Started),
                        ("trim_order", Phase::Completed),
                        ("replace_order", Phase::Started),
                        ("replace_order", Phase::Completed)
                    ]
                );
                assert!(s.test_panel.is_none() && s.debugger.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            if terminal_host {
                let upper = test.debug_bounds("runtime-v1-run-designer").unwrap();
                let actual_body = test
                    .debug_bounds("runtime-terminal-shared-workbench")
                    .expect("normal editor_body actually hosted above terminal dock");
                let bar = test
                    .debug_bounds("studio-document-titlebar")
                    .expect("the one bar above the workbench");
                let properties = test
                    .debug_bounds("toggle-properties")
                    .expect("incumbent Properties panel or edge");
                let actions = test
                    .debug_bounds("toggle-actions")
                    .expect("incumbent Actions panel or edge");
                let dock = test.debug_bounds("runtime-v1-run-dock").unwrap();
                assert!(
                    upper.contains(&actual_body.center())
                        && upper.contains(&bar.center())
                        && bar.bottom() <= actual_body.top()
                );
                assert!(
                    actual_body.contains(&properties.center())
                        && actual_body.contains(&actions.center())
                );
                let canvas = studio.read_with(test, |s, _| s.scroll.bounds());
                assert!(canvas.bottom() <= dock.top());
                if locale == Locale::En {
                    // R4: a wide dock belongs to the centre column. Both side
                    // panels keep their full height beside it.
                    assert_eq!(dock.left(), canvas.left());
                    assert_eq!(dock.right(), canvas.right());
                    assert!(dock.right() <= properties.left() + properties.size.width);
                } else {
                    assert!(dock.size.width <= px(1024.));
                }
                let ready_generation = studio.read_with(test, |s, _| {
                    s.in_memory
                        .as_ref()
                        .unwrap()
                        .active
                        .as_ref()
                        .unwrap()
                        .identity
                        .run
                        .get()
                });
                assert_eq!(ready_generation, 1);
                // The normal body is real, but no command may edit while the
                // current report owns raw values and the exact RunVisit.
                test.simulate_click(properties.center(), Default::default());
                test.simulate_keystrokes("ctrl-z a");
                draw(test);
                assert_eq!(studio.read_with(test, snapshot), before);
                studio.read_with(test, |s, _| {
                    assert!(s.in_memory.is_some() && s.picker.is_none() && s.property.is_none())
                });
                test.update(|w, _| {
                    let ax = w.debug_a11y_tree_json().unwrap();
                    assert!(ax.contains(
                        locale.label(Msg::Source("Return to editing", "Quay lại chỉnh sửa"))
                    ));
                });
                let back = test
                    .debug_bounds("run-results-back")
                    .expect("actual Return to editing");
                // One way back: the toolbar offers no second button for it.
                assert!(test.debug_bounds("runtime-v1-toolbar-return").is_none());
                assert!(test.debug_bounds("runtime-v1-run").is_some());
                assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_none());
                let retired_back = studio.read_with(test, |s, _| {
                    s.in_memory.as_ref().unwrap().controls.back.clone()
                });
                test.simulate_click(back.center(), Default::default());
                draw(test);
                assert!(
                    test.debug_bounds("runtime-terminal-shared-workbench")
                        .is_none()
                );
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_none()
                );
                assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
                // Only after the current raw Panel has been retired does
                // the incumbent normal Studio command run the actual Undo.
                test.simulate_keystrokes("ctrl-z");
                draw(test);
                studio.read_with(test, |s, _| {
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.document().body().len(), 1);
                    assert_ne!(d.workflow_bytes(), before.0);
                    assert!(s.in_memory.is_none());
                    assert!(
                        run_results::RunHistory::current(&s.in_memory_history, &s.document_session)
                            .is_some()
                    );
                });
                open_run_setup(&studio, test);
                draw(test);
                assert!(test.debug_bounds("run-session-history").is_some());
                assert!(test.debug_bounds("run-history-attempt-1").is_some());
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_none()
                );
                test.update(|w, _| {
                    assert!(!w.debug_a11y_tree_json().unwrap().contains("Đơn-2026-08"))
                });
                studio.update_in(test, |s, w, c| {
                    s.invoke_in_memory_back(&retired_back, true, w, c);
                    assert!(s.in_memory.as_ref().is_some_and(|p| p.active.is_none()));
                });
                test.simulate_keystrokes("escape");
                draw(test);
                continue;
            }
            // Problems and Data Lens stand beside the report and change nothing.
            let tool = test
                .debug_bounds("run-dock-tool-problems")
                .expect("terminal Run tools");
            test.simulate_click(tool.center(), Modifiers::default());
            draw(test);
            assert!(test.debug_bounds("run-tool-reading").is_some());
            assert!(test.debug_bounds("run-problem-0").is_none());
            assert!(test.debug_bounds("run-results-reading").is_none());
            assert!(test.debug_bounds("run-tool-back").is_some());
            test.simulate_keystrokes("right");
            draw(test);
            // The selected Trim step binds one declared output.
            assert!(test.debug_bounds("run-lens-0").is_some());
            test.update(|w, c| {
                let tree = w.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("trimmed_label"));
                assert!(!tree.contains("Đơn-2026-08") && !tree.contains("Đơn/2026/08 "));
                assert_eq!(snapshot(studio.read(c), c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("run-tool-reading").is_none());
            assert!(test.debug_bounds("run-results-reading").is_some());
            studio.update_in(test, |s, w, c| {
                let reading = s.in_memory.as_ref().unwrap().controls.reading.clone();
                w.focus(&reading, c);
            });
            draw(test);
            // Actual terminal step states are per authored ID, not inferred
            // from ordinal or output. Explicitly reveal the second node
            // using the native Summary focus row without changing the draft.
            let step = test
                .debug_bounds("run-summary-step-replace_order")
                .expect("actual exact Summary row");
            assert!(step.size.height > px(0.));
            test.simulate_keystrokes("tab tab enter");
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let summary = s
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .summary
                    .as_ref()
                    .unwrap();
                assert_eq!(summary.revealed.as_ref(), Some(&id("replace_order")));
                let row = summary
                    .steps
                    .iter()
                    .find(|step| step.id == id("replace_order"))
                    .unwrap();
                assert!(row.focus.is_focused(w));
                let bounds = s
                    .run_summary_reveal_bounds(&id("replace_order"), w)
                    .unwrap();
                assert!(bounds.intersects(&s.scroll.bounds()));
                assert!(w.debug_a11y_tree_json().unwrap().contains("replace_order"));
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("shift-tab shift-tab");
            draw(test);
            // The same actual report drives tab-specific views; actions
            // cannot re-run or publish on tab activation. Traverse using the
            // native roving tab stop and pointer controls.
            test.simulate_keystrokes("shift-tab right");
            draw(test);
            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(p.controls.section, run_results::NativeTab::Values);
                assert!(
                    p.controls
                        .tab_focus(run_results::NativeTab::Values)
                        .is_focused(w)
                );
            });
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            assert!(test.debug_bounds("run-results-native-history").is_none());
            test.simulate_keystrokes("right");
            draw(test);
            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(p.controls.section, run_results::NativeTab::Debugger);
                assert!(
                    p.controls
                        .tab_focus(run_results::NativeTab::Debugger)
                        .is_focused(w)
                );
            });
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(test.debug_bounds("run-results-native-history").is_some());
            test.update(|w, _| {
                assert!(w.debug_a11y_tree_json().unwrap().contains("replace_order"))
            });
            let history = test.debug_bounds("run-dock-history").unwrap().center();
            test.simulate_click(history, Modifiers::default());
            draw(test);
            assert_eq!(
                studio.read_with(test, |s, _| s.in_memory.as_ref().unwrap().controls.section),
                run_results::NativeTab::History
            );
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(test.debug_bounds("run-results-native-history").is_some());
            let (old_report_identity, old_report_tab) = studio.read_with(test, |s, _| {
                let p = s.in_memory.as_ref().unwrap();
                (
                    p.active.as_ref().unwrap().identity,
                    p.controls
                        .tab_focus(run_results::NativeTab::History)
                        .clone(),
                )
            });
            test.simulate_keystrokes("home tab");
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            assert_eq!(studio.read_with(test, snapshot), before);
            test.simulate_keystrokes("ctrl-j");
            draw(test);
            let line = test
                .debug_bounds("runtime-v1-compact-line")
                .expect("explicit collapsed Run status line");
            assert!(line.size.height > px(0.) && line.size.height <= px(44.));
            assert_eq!(
                test.debug_bounds("runtime-v1-run-dock")
                    .unwrap()
                    .size
                    .height,
                px(44.)
            );
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(test.debug_bounds("run-dock-expand").is_some());
            studio.read_with(test, |s, _| {
                assert_eq!(
                    s.in_memory
                        .as_ref()
                        .unwrap()
                        .active
                        .as_ref()
                        .unwrap()
                        .identity,
                    old_report_identity
                );
                assert!(s.in_memory.as_ref().unwrap().collapsed);
            });
            let old_chip =
                studio.read_with(test, |s, _| s.in_memory.as_ref().unwrap().dock_chip.clone());
            if chip {
                let hit = test
                    .debug_bounds("designer-runtime-open")
                    .expect("actual collapsed Run status chip");
                assert!(
                    test.debug_bounds("studio-document-titlebar")
                        .unwrap()
                        .contains(&hit.center())
                );
                assert_eq!(
                    hit.size.width,
                    px(if locale == Locale::En { 176. } else { 36. })
                );
                assert_eq!(
                    test.debug_bounds("designer-runtime-caption").is_some(),
                    locale == Locale::En
                );
                test.update(|w, _| {
                    assert!(
                        w.debug_a11y_tree_json()
                            .unwrap()
                            .contains(ExecutionStatus::Succeeded.label(locale))
                    );
                });
                if locale == Locale::En {
                    test.simulate_click(hit.center(), Modifiers::default());
                } else {
                    test.simulate_keystrokes("tab tab");
                    draw(test);
                    test.update(|w, _| assert!(old_chip.is_focused(w) && old_chip.is_rendered(w)));
                    test.simulate_keystrokes("enter");
                }
            } else {
                test.simulate_keystrokes("ctrl-j");
            }
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            if chip {
                assert!(test.debug_bounds("designer-runtime-open").is_none());
                let status = test.debug_bounds("designer-runtime-status").unwrap();
                assert_eq!(
                    status.size.width,
                    px(if locale == Locale::En { 176. } else { 36. })
                );
                assert_eq!(
                    test.debug_bounds("designer-runtime-caption").is_some(),
                    locale == Locale::En
                );
                test.update(|w, _| {
                    assert!(
                        w.debug_a11y_tree_json()
                            .unwrap()
                            .contains(ExecutionStatus::Succeeded.label(locale))
                    );
                });
                studio.read_with(test, |s, _| {
                    let p = s.in_memory.as_ref().unwrap();
                    assert!(!p.collapsed);
                    assert_eq!(p.active.as_ref().unwrap().identity, old_report_identity);
                    assert_eq!(p.controls.section, run_results::NativeTab::Summary);
                });
            }
            test.simulate_resize(size(px(352.), px(260.)));
            draw(test);
            assert_eq!(
                test.debug_bounds("runtime-v1-run-dock")
                    .unwrap()
                    .size
                    .height,
                px(44.)
            );
            assert!(test.debug_bounds("run-dock-expand").is_none());
            assert!(test.debug_bounds("run-dock-back").is_some());
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            test.simulate_resize(size(px(640.), px(430.)));
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            assert_eq!(studio.read_with(test, snapshot), before);
            // R4 W1-3: the actual terminal report is now a lower native
            // sibling of the authored Designer, not a centered result modal.
            for (width, height) in [(1280., 720.), (640., 430.), (352., 320.)] {
                test.simulate_resize(size(px(width), px(height)));
                draw(test);
                let designer = test
                    .debug_bounds("runtime-v1-run-designer")
                    .expect("real Designer above terminal Run dock");
                let dock = test
                    .debug_bounds("runtime-v1-run-dock")
                    .expect("actual native Run dock");
                let reading = test.debug_bounds("run-results-reading").unwrap();
                let summary_layout = test.debug_bounds("run-summary-layout").unwrap();
                let step_group = test.debug_bounds("run-summary-steps").unwrap();
                let output_group = test.debug_bounds("run-results-native-outputs").unwrap();
                let first_step = test.debug_bounds("run-summary-step-trim_order").unwrap();
                let receipt = test.debug_bounds("run-results-success-receipt").unwrap();
                assert!(test.debug_bounds("run-results-diagnostic").is_none());
                assert!(summary_layout.bottom() <= receipt.top());
                assert!(first_step.top() < receipt.top());
                // The 220px compact VI/EN dock must expose an actual first
                // authored step, not only the already-successful preflight.
                if width == 640. {
                    assert!(first_step.intersects(&reading));
                }
                assert!(
                    summary_layout.left() >= reading.left()
                        && summary_layout.right() <= reading.right()
                );
                if width > 1100. {
                    assert!(step_group.right() <= output_group.left());
                    assert_eq!(step_group.top(), output_group.top());
                } else {
                    assert!(step_group.bottom() <= output_group.top());
                    assert_eq!(step_group.left(), output_group.left());
                }
                assert!(test.debug_bounds("run-results-native-history").is_none());
                let tabs = test.debug_bounds("run-dock-tabs").unwrap();
                let back = test.debug_bounds("run-results-back").unwrap();
                let head = test.debug_bounds("run-dock-head").unwrap();
                let primary = test.debug_bounds("run-dock-head-primary").unwrap();
                let status = test.debug_bounds("run-results-status").unwrap();
                let meta = test.debug_bounds("run-dock-head-meta").unwrap();
                let collapse = test.debug_bounds("run-dock-collapse").unwrap();
                assert!(head.top() >= dock.top() && head.bottom() <= tabs.top());
                assert!(
                    status.left() >= dock.left()
                        && collapse.right() <= dock.right()
                        && status.right() <= collapse.left()
                );
                if width < 620. {
                    assert!(
                        meta.top() >= primary.bottom() && meta.bottom() <= head.bottom(),
                        "compact head must actually place metadata on second row"
                    );
                } else {
                    assert!(
                        meta.intersects(&primary)
                            && status.right() <= meta.left()
                            && meta.right() <= collapse.left()
                    );
                }
                assert!(collapse.size.height >= px(24.) && back.size.height >= px(24.));
                assert!(
                    tabs.top() >= dock.top()
                        && tabs.bottom() <= reading.top()
                        && tabs.right() <= dock.right()
                );
                for selector in [
                    "run-dock-summary",
                    "run-dock-values",
                    "run-dock-debugger",
                    "run-dock-history",
                ] {
                    let tab = test.debug_bounds(selector).unwrap();
                    assert!(
                        tab.left() >= dock.left()
                            && tab.right() <= dock.right()
                            && tab.bottom() <= reading.top()
                    );
                }
                let canvas = studio.read_with(test, |s, _| s.scroll.bounds());
                assert!(designer.size.height > px(0.) && canvas.bottom() <= dock.top());
                if dock.size.width == px(width) {
                    assert!(designer.bottom() <= dock.top());
                } else {
                    assert_eq!(dock.left(), canvas.left());
                    assert_eq!(dock.right(), canvas.right());
                }
                assert!(dock.bottom() <= px(height) && dock.right() <= px(width));
                let expected = (height * 0.36_f32)
                    .clamp(220., 340.)
                    .min((height - 72.).max(0.));
                assert!(
                    (f32::from(dock.size.height) - expected).abs() <= 1.,
                    "actual default dock uses R4 36% / 220–340px target"
                );
                assert!(
                    reading.size.height > px(0.)
                        && !reading.intersects(&back)
                        && dock.contains(&back.center())
                        && back.bottom() <= dock.bottom()
                );
                assert_eq!(studio.read_with(test, snapshot), before);
                // Attempt an edit/undo through the locked upper view.
                // Starting on actual rendered Collapse ensures this catches
                // recovery even when the previous focus is valid in Tab order.
                test.update(|w, c| {
                    let s = studio.read(c);
                    let collapse = s.in_memory.as_ref().unwrap().dock_toggle.clone();
                    assert!(collapse.is_rendered(w));
                    w.focus(&collapse, c);
                });
                test.simulate_click(designer.center(), Modifiers::default());
                draw(test);
                test.update(|w, c| {
                    let panel = studio.read(c).in_memory.as_ref().unwrap();
                    assert!(
                        panel.controls.reading.is_rendered(w)
                            && panel.controls.reading.is_focused(w)
                            || panel.controls.back.is_rendered(w)
                                && panel.controls.back.is_focused(w)
                    );
                });
                test.simulate_keystrokes("ctrl-z a delete");
                draw(test);
                assert_eq!(studio.read_with(test, snapshot), before);
                test.update(|w, c| {
                    let s = studio.read(c);
                    let panel = s.in_memory.as_ref().unwrap();
                    assert!(
                        panel.controls.reading.is_rendered(w)
                            && panel.controls.reading.is_focused(w)
                            || panel.controls.back.is_rendered(w)
                                && panel.controls.back.is_focused(w)
                    );
                    assert!(s.picker.is_none() && s.property.is_none());
                });
            }
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(
                test.debug_bounds("run-results-output-trimmed_label")
                    .is_none()
            );
            assert!(test.debug_bounds("run-results-reading").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
            open_run_setup(&studio, test);
            draw(test);
            assert!(test.debug_bounds("run-session-history").is_some());
            // TestApp debug selectors are &'static. Resolve only actual
            // generations of this exact authored fixture (the optional
            // held-Stop precursor is attempt 1), not a guessed selector.
            assert_eq!(old_report_identity.run.get(), if shortcut { 2 } else { 1 });
            let old_history_selector = if shortcut {
                "run-history-attempt-2"
            } else {
                "run-history-attempt-1"
            };
            assert!(test.debug_bounds(old_history_selector).is_some());
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            test.simulate_keystrokes("shift-tab pagedown");
            draw(test);
            test.update(|w, c| {
                assert!(
                    studio
                        .read(c)
                        .in_memory
                        .as_ref()
                        .unwrap()
                        .setup_history_focus
                        .is_focused(w)
                )
            });
            test.simulate_keystrokes("tab");
            draw(test);
            studio.update_in(test, |s, w, c| {
                s.invoke_in_memory_action(&old_launch, false, w, c);
                s.invoke_in_memory_back(&old_back, false, w, c);
                if chip {
                    s.activate_run_status_chip(&old_chip, w, c);
                    assert!(!s.in_memory.as_ref().unwrap().collapsed);
                }
                s.invoke_in_memory_tab(
                    old_report_identity,
                    run_results::NativeTab::History,
                    &old_report_tab,
                    w,
                    c,
                );
                assert_eq!(
                    s.in_memory.as_ref().unwrap().controls.section,
                    run_results::NativeTab::Summary
                );
                assert!(
                    s.in_memory
                        .as_ref()
                        .is_some_and(|panel| panel.active.is_none())
                );
            });
            let submit = test.debug_bounds("runtime-v1-submit").unwrap().center();
            test.simulate_click(submit, Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-reading").is_some() {
                    break;
                }
            }
            let fresh = studio.read_with(test, |s, _| {
                s.in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .identity
            });
            assert!(fresh.run > old_report_identity.run);
            let history = test.debug_bounds("run-dock-history").unwrap().center();
            test.simulate_click(history, Modifiers::default());
            draw(test);
            assert_eq!(fresh.run.get(), old_report_identity.run.get() + 1);
            let fresh_history_selector = if shortcut {
                "run-history-attempt-3"
            } else {
                "run-history-attempt-2"
            };
            let current = test.debug_bounds(fresh_history_selector).unwrap();
            let previous = test.debug_bounds(old_history_selector).unwrap();
            assert!(current.bottom() <= previous.top());
            assert!(current.size.height >= px(26.) && previous.size.height >= px(26.));
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            // Run again retires this exact report and starts one new visit of
            // the same draft. The retired control cannot start another.
            let retired =
                studio.read_with(test, |s, _| s.in_memory.as_ref().unwrap().run_again.clone());
            let again = test.debug_bounds("run-dock-again").unwrap().center();
            test.simulate_click(again, Modifiers::default());
            for _ in 0..12 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-reading").is_some() {
                    break;
                }
            }
            studio.update_in(test, |s, w, c| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                assert_eq!(active.identity.run.get(), fresh.run.get() + 1);
                assert_eq!(
                    active.report.as_ref().unwrap().terminal,
                    runtime_v1::Terminal::Succeeded
                );
                s.invoke_run_again(fresh, &retired, w, c);
                assert_eq!(s.in_memory_generation, fresh.run.get() + 1);
                assert!(s.in_memory.as_ref().unwrap().active.is_some());
            });
            // Run on the bar is still Run, and does the same. The bar needs
            // more height than the last size above.
            test.simulate_resize(size(px(640.), px(430.)));
            draw(test);
            let run = test.debug_bounds("runtime-v1-run").unwrap().center();
            // Until now Stop was in this place: a late press starts nothing.
            test.simulate_click(run, Modifiers::default());
            test.simulate_click(run, Modifiers::default());
            draw(test);
            studio.read_with(test, |s, _| {
                assert_eq!(s.in_memory_generation, fresh.run.get() + 1);
            });
            test.executor().advance_clock(RUN_AFTER_STOP);
            test.simulate_click(run, Modifiers::default());
            for _ in 0..12 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-reading").is_some() {
                    break;
                }
            }
            studio.read_with(test, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                assert_eq!(active.identity.run.get(), fresh.run.get() + 2);
                assert!(active.report.is_some());
            });
            // A visit that lost its worker has no report: nobody knows what it
            // did, so one press on the bar does not run the draft again.
            test.executor().advance_clock(RUN_AFTER_STOP);
            studio.update_in(test, |s, _, c| {
                let panel = s.in_memory.as_mut().unwrap();
                let active = panel.active.as_mut().unwrap();
                (active.report, active.ended, active.summary) = (None, None, None);
                active.disconnected = true;
                c.notify();
            });
            draw(test);
            let run = test.debug_bounds("runtime-v1-run").unwrap().center();
            test.simulate_click(run, Modifiers::default());
            draw(test);
            studio.read_with(test, |s, _| {
                assert!(!s.bar_run_ready());
                assert_eq!(s.in_memory_generation, fresh.run.get() + 2);
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                assert!(active.disconnected);
            });
            test.simulate_resize(size(px(352.), px(320.)));
            draw(test);
            test.simulate_keystrokes("escape");
            draw(test);
            assert_eq!(studio.read_with(test, snapshot), before);
            // Actual same-wire replacement is a new session; neither old
            // metadata nor old values can attach to it.
            studio.update_in(test, |s, w, c| {
                let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
                    lensweft_editor::workflow::decode(&wire).unwrap()
                else {
                    panic!("exact saved wire");
                };
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                assert!(s.in_memory_history.is_none());
            });
            draw(test);
            open_run_setup(&studio, test);
            draw(test);
            assert!(test.debug_bounds("run-session-history").is_none());
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            test.simulate_keystrokes("escape");
            draw(test);
        }
    }
    #[gpui::test]
    fn runtime_run_requests_only_exact_referenced_text_inputs_and_executes_them(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |v: &str| Id::new(v).unwrap();
        let vars: Vec<Variable> = [
            ("source", "Source", Scope::Input, Scalar::Text),
            ("replacement", "Replacement", Scope::Input, Scalar::Text),
            ("unused_flag", "Unrelated", Scope::Input, Scalar::Boolean),
            ("result", "Result", Scope::Output, Scalar::Text),
        ]
        .into_iter()
        .map(|(key, name, scope, ty)| Variable {
            id: id(key),
            name: name.into(),
            scope,
            ty,
        })
        .collect();
        for locale in [Locale::En, Locale::Vi] {
            let doc =
                WorkflowDocument::with_variables(id("runtime_inputs"), 0, vec![], vars.clone())
                    .unwrap();
            let mut authored = WorkflowDraft::new("Run with two inputs", EditorSession::new(doc));
            let doc = authored.editor().document();
            let slot = InsertionSlot {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                scope: vec![],
                left: None,
                right: None,
            };
            let action = Action::catalog(
                "text.replace",
                1,
                Bindings {
                    inputs: [
                        ("text".into(), Input::Variable(id("source"))),
                        ("from".into(), Input::Text("/".into())),
                        ("to".into(), Input::Variable(id("replacement"))),
                    ]
                    .into(),
                    outputs: [("text".into(), id("result"))].into(),
                },
            )
            .unwrap();
            authored
                .dispatch(Command::InsertAction {
                    slot,
                    node_id: id("replace"),
                    action,
                })
                .unwrap();
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(1024.), px(768.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(authored))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            let setup_dock = test
                .debug_bounds("runtime-v1-run-dock")
                .expect("real setup dock before execution");
            let authored_canvas = studio.read_with(test, |s, _| s.scroll.bounds());
            let setup_reading = test.debug_bounds("runtime-v1-setup-aperture").unwrap();
            let launch_control = test.debug_bounds("runtime-v1-submit").unwrap();
            assert!(authored_canvas.bottom() <= setup_dock.top());
            assert!(
                setup_reading.bottom() <= launch_control.top()
                    && launch_control.bottom() <= setup_dock.bottom()
            );
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            assert!(test.debug_bounds("runtime-v1-input-source").is_some());
            assert!(test.debug_bounds("runtime-v1-input-replacement").is_some());
            assert!(test.debug_bounds("runtime-v1-input-unused_flag").is_none());
            assert!(test.debug_bounds("run-results-sent-inputs").is_none());

            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert_eq!(p.inputs.len(), 2);
                assert!(p.inputs[0].field.focus_handle(c).is_focused(w));
            });
            test.simulate_input("Đơn/2026/08");
            test.simulate_keystrokes("tab");
            draw(test);
            test.update(|w, c| {
                assert!(
                    studio.read(c).in_memory.as_ref().unwrap().inputs[1]
                        .field
                        .focus_handle(c)
                        .is_focused(w)
                )
            });
            test.simulate_input("-");
            test.simulate_resize(size(px(352.), px(320.)));
            draw(test);
            let compact_dock = test.debug_bounds("runtime-v1-run-dock").unwrap();
            let compact_reading = test.debug_bounds("runtime-v1-setup-aperture").unwrap();
            let compact_launch = test.debug_bounds("runtime-v1-submit").unwrap();
            assert!(
                compact_reading.size.height > px(0.)
                    && compact_reading.bottom() <= compact_launch.top()
            );
            assert!(
                compact_launch.bottom() <= compact_dock.bottom()
                    && compact_dock.bottom() <= px(320.)
            );
            assert!(
                test.debug_bounds("runtime-v1-run-designer")
                    .unwrap()
                    .bottom()
                    <= compact_dock.top()
            );
            // Compact setup reflow must not replace current input entities or
            // the actual admitted user inputs. Traverse the actual input
            // controls again through the bounded dock before launching.
            test.simulate_keystrokes("shift-tab");
            draw(test);
            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert!(p.inputs[0].field.focus_handle(c).is_focused(w));
                assert_eq!(p.inputs[0].field.read(c).value(), "Đơn/2026/08");
            });
            test.simulate_keystrokes("tab");
            draw(test);
            test.update(|w, c| {
                let p = studio.read(c).in_memory.as_ref().unwrap();
                assert!(p.inputs[1].field.focus_handle(c).is_focused(w));
                assert_eq!(p.inputs[1].field.read(c).value(), "-");
                let mut item = p.setup_scroll.bounds_for_item(1).unwrap();
                item.origin += p.setup_scroll.offset();
                assert!(item.intersects(&p.setup_scroll.bounds()));
            });
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-output-result").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("run-results-output-result").is_some());
            // No new input display in Summary; Values shows only the actual
            // coordinator submission, in declaration order, beside outputs.
            assert!(test.debug_bounds("run-results-sent-inputs").is_none());
            assert!(test.debug_bounds("run-results-locals-disclosure").is_none());
            let values = test.debug_bounds("run-dock-values").unwrap().center();
            test.simulate_click(values, Modifiers::default());
            draw(test);
            assert!(test.debug_bounds("run-results-sent-inputs").is_some());
            let source = test.debug_bounds("run-results-input-source").unwrap();
            let replacement = test.debug_bounds("run-results-input-replacement").unwrap();
            let outputs = test.debug_bounds("run-results-native-outputs").unwrap();
            let locals = test.debug_bounds("run-results-locals-disclosure").unwrap();
            assert!(source.bottom() <= replacement.top());
            assert!(replacement.bottom() <= outputs.top() && outputs.bottom() <= locals.top());
            assert!(test.debug_bounds("run-results-input-unused_flag").is_none());
            test.update(|w, c| {
                let ax = w.debug_a11y_tree_json().unwrap();
                assert!(ax.contains("Đơn/2026/08"));
                assert!(ax.contains(locale.label(Msg::Source(
                    "Local variables · not shown",
                    "Biến cục bộ · không hiện"
                ))));
                assert!(ax.contains(locale.label(Msg::Source("Available", "Có sẵn"))));
                assert!(ax.contains(locale.label(Msg::Source("Sent", "Đã gửi"))));
                let report = studio
                    .read(c)
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap();
                assert_eq!(report.sent_inputs.len(), 2);
                assert_eq!(
                    report.report.as_ref().unwrap().terminal,
                    runtime_v1::Terminal::Succeeded
                );
            });
            test.update(|w, c| {
                assert!(w.debug_a11y_tree_json().unwrap().contains("Đơn-2026-08"));
                assert_eq!(snapshot(studio.read(c), c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("run-results-output-result").is_none());
            assert!(test.debug_bounds("run-results-sent-inputs").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }

    #[gpui::test]
    fn r4_native_run_value_preview_escapes_controls_and_edge_spaces_from_actual_output(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let id = |v: &str| Id::new(v).unwrap();
        let source = "  Đơn/2026\t\n\u{202e}x  ";
        let actual = "  Đơn-2026\t\n\u{202e}x  ";
        for locale in [Locale::En, Locale::Vi] {
            let doc = WorkflowDocument::with_variables(
                id("r4_preview"),
                0,
                vec![],
                vec![Variable {
                    id: id("result"),
                    name: "Result".into(),
                    ty: Scalar::Text,
                    scope: Scope::Output,
                }],
            )
            .unwrap();
            let mut authored = WorkflowDraft::new("R4 actual preview", EditorSession::new(doc));
            let doc = authored.editor().document();
            let slot = InsertionSlot {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                scope: vec![],
                left: None,
                right: None,
            };
            let action = Action::catalog(
                "text.replace",
                1,
                Bindings {
                    inputs: [
                        ("text".into(), Input::Text(source.into())),
                        ("from".into(), Input::Text("/".into())),
                        ("to".into(), Input::Text("-".into())),
                    ]
                    .into(),
                    outputs: [("text".into(), id("result"))].into(),
                },
            )
            .unwrap();
            authored
                .dispatch(Command::InsertAction {
                    slot,
                    node_id: id("replace"),
                    action,
                })
                .unwrap();
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(640.), px(720.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(Draft::new(authored))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-output-result").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("run-results-output-result").is_some());
            // The exact byte size belongs to the full-width Values tab.
            let values = test.debug_bounds("run-dock-values").unwrap();
            test.simulate_click(values.center(), Modifiers::default());
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let report = s
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .report
                    .as_ref()
                    .unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert!(matches!(
                    report.outputs.as_slice(),
                    [(output, Value::Text(value))] if output == &id("result") && value == actual
                ));
                let ax = w.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&ax).unwrap();
                let preview = "\"··Đơn-2026[U+0009][U+000A][U+202E]x··\"";
                let safe = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| node["aria"]["label"] == preview);
                assert!(safe, "native Run output exposes the exact safe preview");
                let byte_caption = format!(
                    "{} {} (UTF-8)",
                    locale.quantity(actual.len()),
                    if locale == Locale::En {
                        "bytes"
                    } else {
                        "byte"
                    }
                );
                assert!(
                    tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|node| node["aria"]["label"] == byte_caption)
                );
                assert!(!ax.contains('\u{202e}'));
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("run-results-output-result").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }
    #[gpui::test]
    fn r4_studio_authored_find_check_goes_to_exact_value_then_fresh_run(app: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let wire = json!({"schema_version":1,"workflow_id":"r4_find_check","name":"Synthetic field repair",
            "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"result","name":"Result","type":"Text","scope":"output"}],
            "body":[{"kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"x/y"}},
                "from":{"kind":"literal","value":{"type":"Text","value":""}},
                "to":{"kind":"literal","value":{"type":"Text","value":"-"}}},
                "outputs":{"text":"result"}}]
        });
        for locale in [Locale::En, Locale::Vi] {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("loaded authored empty Find is repairable")
            };
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(640.), px(720.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |test: &mut VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().undo_depth())
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            let generation = studio.read_with(test, |s, _| s.in_memory_generation);
            for attempt in 0..2 {
                test.simulate_keystrokes("ctrl-f5");
                draw(test);
                assert!(test.debug_bounds("runtime-v1-go-to-field").is_some());
                assert!(test.debug_bounds("runtime-v1-submit").is_none());
                studio.read_with(test, |s, _| {
                    let panel = s.in_memory.as_ref().unwrap();
                    assert_eq!(
                        panel.execution_status(s),
                        Some(ExecutionStatus::FieldRepair)
                    );
                    assert!(panel.active.is_none());
                    assert_eq!(s.in_memory_generation, generation);
                });
                if locale == Locale::En {
                    let go = test.debug_bounds("runtime-v1-go-to-field").unwrap();
                    test.simulate_click(go.center(), Modifiers::default());
                } else {
                    test.simulate_keystrokes("enter");
                }
                draw(test);
                studio.update_in(test, |s, w, c| {
                    assert!(s.in_memory.is_none());
                    let picker = s.picker.as_ref().expect("native Single configuration");
                    assert!(matches!(&picker.phase,crate::studio::Phase::Bindings(form) if form.editing()));
                    assert!(
                        picker.phase.focus_handle(c).is_focused(w),
                        "Go to field focuses actual Value editor"
                    );
                    assert_eq!(
                        s.document
                            .editable()
                            .unwrap()
                            .selected
                            .as_ref()
                            .unwrap()
                            .as_str(),
                        "replace"
                    );
                    assert_eq!(snapshot(s, c), before);
                    assert_eq!(s.in_memory_generation, generation);
                });
                test.simulate_input("/");
                draw(test);
                assert_eq!(studio.read_with(test, snapshot), before);
                let control = test
                    .debug_bounds(if attempt == 0 {
                        "cancel-insert"
                    } else {
                        "commit-insert"
                    })
                    .unwrap();
                test.simulate_click(control.center(), Modifiers::default());
                draw(test);
                if attempt == 0 {
                    assert_eq!(studio.read_with(test, snapshot), before);
                }
            }
            let repaired = studio.read_with(test, snapshot);
            let mut expected: serde_json::Value = serde_json::from_slice(&before.0).unwrap();
            expected["revision"] = json!(2);
            expected["body"][0]["inputs"]["from"]["value"]["value"] = json!("/");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&repaired.0).unwrap(),
                expected
            );
            assert_eq!(repaired.1, before.1 + 1);
            let recheck = test
                .debug_bounds("runtime-v1-check-again")
                .expect("successful exact native repair offers explicit Run check");
            assert_eq!(
                studio.read_with(test, |s, _| s.in_memory_generation),
                generation
            );
            if locale == Locale::En {
                open_run_setup(&studio, test);
            } else {
                test.simulate_click(recheck.center(), Modifiers::default());
            }
            draw(test);
            assert!(test.debug_bounds("runtime-v1-go-to-field").is_none());
            assert_eq!(
                studio.read_with(test, |s, _| s.in_memory_generation),
                generation
            );
            studio.read_with(test, |s, _| {
                assert!(s.run_recheck.is_none());
                assert!(s.in_memory.as_ref().unwrap().active.is_none());
            });
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("run-results-output-result").is_some() {
                    break;
                }
            }
            studio.read_with(test, |s, c| {
                assert_eq!(s.in_memory_generation, generation + 1);
                let report = s
                    .in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .report
                    .as_ref()
                    .unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert!(
                    matches!(report.outputs.as_slice(), [(id, Value::Text(value))]
                    if id.as_str() == "result" && value == "x-y")
                );
                assert_eq!(snapshot(s, c), repaired);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            test.simulate_keystrokes("ctrl-z");
            draw(test);
            let undone = studio.read_with(test, snapshot);
            expected["revision"] = json!(3);
            expected["body"][0]["inputs"]["from"]["value"]["value"] = json!("");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&undone.0).unwrap(),
                expected
            );
            assert_eq!(undone.1, before.1);
        }
    }
    #[gpui::test]
    fn r4_run_check_again_discovers_next_authored_find_and_rejects_stale_repair_notice(
        app: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let wire = json!({"schema_version":1,"workflow_id":"r4_two_find_checks","name":"Synthetic two repairs",
            "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"result","name":"Result","type":"Text","scope":"output"}],
            "body":[{"kind":"action","id":"first_replace","action":"text.replace","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"x/y"}},
                "from":{"kind":"literal","value":{"type":"Text","value":""}},
                "to":{"kind":"literal","value":{"type":"Text","value":"-"}}},"outputs":{"text":"result"}},
                {"kind":"action","id":"second_replace","action":"text.replace","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a/b"}},
                "from":{"kind":"literal","value":{"type":"Text","value":""}},
                "to":{"kind":"literal","value":{"type":"Text","value":"-"}}},"outputs":{"text":"result"}}]});
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("loaded two authored repairs")
        };
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1024.), px(768.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = Locale::Vi;
            s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        let draw = |t: &mut VisualTestContext| {
            t.run_until_parked();
            t.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let click = |t: &mut VisualTestContext, selector: &'static str| {
            let p = t.debug_bounds(selector).unwrap();
            t.simulate_click(p.center(), Modifiers::default());
        };
        let snapshot = |s: &Studio, _: &App| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().undo_depth(),
                s.in_memory_generation,
            )
        };
        draw(test);
        let before = studio.read_with(test, snapshot);
        test.simulate_keystrokes("ctrl-f5");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-previous").is_none());
        click(test, "runtime-v1-check-next");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-next").is_none());
        test.simulate_keystrokes("left");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-previous").is_none());
        test.simulate_keystrokes("right");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-next").is_none());
        assert_eq!(studio.read_with(test, snapshot), before);
        click(test, "runtime-v1-go-to-field");
        draw(test);
        studio.read_with(test, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "second_replace"
            )
        });
        test.simulate_input("/");
        draw(test);
        click(test, "commit-insert");
        draw(test);
        let first = studio.read_with(test, snapshot);
        assert_eq!(first.1, before.1 + 1);
        assert_eq!(first.2, before.2);
        click(test, "runtime-v1-check-again");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-submit").is_none());
        click(test, "runtime-v1-go-to-field");
        draw(test);
        studio.read_with(test, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "first_replace"
            )
        });
        test.simulate_input("/");
        draw(test);
        click(test, "cancel-insert");
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-again").is_none());
        assert_eq!(studio.read_with(test, snapshot), first);
        test.simulate_keystrokes("ctrl-f5");
        draw(test);
        click(test, "runtime-v1-go-to-field");
        draw(test);
        test.simulate_input("/");
        draw(test);
        click(test, "commit-insert");
        draw(test);
        let both = studio.read_with(test, snapshot);
        assert_eq!(both.1, before.1 + 2);
        assert_eq!(both.2, before.2);
        let old_button = test.debug_bounds("runtime-v1-check-again").unwrap();
        // A semantic-identical replacement must retire the physical Check again visit.
        studio.update_in(test, |s, w, c| {
            let OpenedWorkflow::Editable(replacement) = decode(&both.0).unwrap() else {
                panic!("reopen")
            };
            s.replace_document(
                Document::Editable(Box::new(Draft::new(replacement))),
                "",
                w,
                c,
            );
            c.notify();
        });
        draw(test);
        assert!(test.debug_bounds("runtime-v1-check-again").is_none());
        test.simulate_click(old_button.center(), Modifiers::default());
        draw(test);
        studio.read_with(test, |s, _| {
            assert!(s.in_memory.is_none());
            assert_eq!(s.in_memory_generation, before.2);
        });
    }
    #[gpui::test]
    fn r4_authored_utf8_bound_check_reports_exact_field_and_repairs_without_a_run(
        app: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use lensweft_runtime::portable_text::MAX_TEXT_BYTES;
        use serde_json::json;
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let oversized = "é".repeat(MAX_TEXT_BYTES / 2 + 1);
        let wire = json!({"schema_version":1,"workflow_id":"r4_literal_check","name":"Synthetic UTF8 repair",
            "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"result","name":"Result","type":"Text","scope":"output"}],
            "body":[{"kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"x/y"}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":{"kind":"literal","value":{"type":"Text","value":oversized}}},
                "outputs":{"text":"result"}}]});
        for locale in [Locale::En, Locale::Vi] {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("oversized authored literal remains repairable")
            };
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(640.), px(720.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |t: &mut VisualTestContext| {
                t.run_until_parked();
                t.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |t: &mut VisualTestContext, selector: &'static str| {
                let p = t.debug_bounds(selector).unwrap();
                t.simulate_click(p.center(), Modifiers::default());
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().undo_depth(),
                    s.in_memory_generation,
                )
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-submit").is_none());
            test.update(|w, _| {
                let ax = w.debug_a11y_tree_json().unwrap();
                let expected = format!("{} {} / {} {}. {}",
                    locale.label(Msg::Source("Authored value:", "Giá trị đã soạn:")),
                    locale.quantity(MAX_TEXT_BYTES + 2), locale.quantity(MAX_TEXT_BYTES),
                    locale.label(Msg::Source("UTF-8 bytes", "byte UTF-8")),
                    locale.label(Msg::Source("Reduce the value, apply, then Check Run again.", "Rút ngắn giá trị, áp dụng rồi kiểm tra lại.")));
                let tree:serde_json::Value=serde_json::from_str(&ax).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node|node["aria"]["label"]==expected),
                    "actual accessibility node must disclose exact localized byte count, limit and repair instruction");
                assert!(!ax.contains(&"é".repeat(128)));
            });
            click(test, "runtime-v1-go-to-field");
            draw(test);
            studio.update_in(test, |s, w, c| {
                assert!(
                    s.picker
                        .as_ref()
                        .unwrap()
                        .phase
                        .focus_handle(c)
                        .is_focused(w)
                );
                assert!(s.in_memory.is_none());
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("-");
            draw(test);
            assert_eq!(studio.read_with(test, snapshot), before);
            click(test, "commit-insert");
            draw(test);
            let repaired = studio.read_with(test, snapshot);
            let mut expected = wire.clone();
            expected["revision"] = json!(2);
            expected["body"][0]["inputs"]["to"]["value"]["value"] = json!("-");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&repaired.0).unwrap(),
                expected
            );
            assert_eq!(repaired.1, before.1 + 1);
            assert_eq!(repaired.2, before.2);
            click(test, "runtime-v1-check-again");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-go-to-field").is_none());
            assert!(test.debug_bounds("runtime-v1-submit").is_some());
            assert_eq!(studio.read_with(test, snapshot), repaired);
            test.simulate_keystrokes("escape");
            draw(test);
            // Exact UTF-8 boundary must not become a false field refusal.
            let mut exact = wire.clone();
            exact["body"][0]["inputs"]["to"]["value"]["value"] =
                json!("é".repeat(MAX_TEXT_BYTES / 2));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&exact).unwrap()).unwrap()
            else {
                panic!("exact authored bound")
            };
            studio.update_in(test, |s, w, c| {
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-go-to-field").is_none());
            // The same button is Stop while this large value is still running.
            studio.read_with(test, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                assert!(panel.active.is_some(), "{:?}", panel.execution_status(s));
            });
            assert_eq!(
                studio.read_with(test, |s, _| s.in_memory_generation),
                before.2 + 1,
                "nothing to ask, so Run starts"
            );
        }
    }
    #[gpui::test]
    fn r4_set_v1_oversized_literal_checks_exact_input_not_same_key_output(
        app: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use lensweft_runtime::portable_text::MAX_TEXT_BYTES;
        use serde_json::json;
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let oversized = "é".repeat(MAX_TEXT_BYTES / 2 + 1);
        let wire = json!({"schema_version":1,"workflow_id":"r4_set_literal_check","name":"Synthetic Set UTF8 repair",
            "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"result","name":"Result","type":"Text","scope":"output"}],
            "body":[{"kind":"action","id":"set","action":"var.set","version":1,
                "inputs":{"value":{"kind":"literal","value":{"type":"Text","value":oversized}}},
                "outputs":{"value":"result"}}]});
        for locale in [Locale::En, Locale::Vi] {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("oversized authored literal remains repairable")
            };
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(640.), px(720.))
            });
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.activate_window();
                w.focus(&s.focus, c);
                c.notify();
            });
            let draw = |t: &mut VisualTestContext| {
                t.run_until_parked();
                t.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
            };
            let click = |t: &mut VisualTestContext, selector: &'static str| {
                let p = t.debug_bounds(selector).unwrap();
                t.simulate_click(p.center(), Modifiers::default());
            };
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.editor().undo_depth(),
                    s.in_memory_generation,
                )
            };
            draw(test);
            let before = studio.read_with(test, snapshot);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-submit").is_none());
            test.update(|w, _| {
                let ax = w.debug_a11y_tree_json().unwrap();
                let expected = format!("{} {} / {} {}. {}",
                    locale.label(Msg::Source("Authored value:", "Giá trị đã soạn:")),
                    locale.quantity(MAX_TEXT_BYTES + 2), locale.quantity(MAX_TEXT_BYTES),
                    locale.label(Msg::Source("UTF-8 bytes", "byte UTF-8")),
                    locale.label(Msg::Source("Reduce the value, apply, then Check Run again.", "Rút ngắn giá trị, áp dụng rồi kiểm tra lại.")));
                let tree:serde_json::Value=serde_json::from_str(&ax).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node|node["aria"]["label"]==expected),
                    "actual accessibility node must disclose exact localized byte count, limit and repair instruction");
                assert!(!ax.contains(&"é".repeat(128)));
            });
            click(test, "runtime-v1-go-to-field");
            draw(test);
            studio.update_in(test, |s, w, c| {
                assert!(
                    s.picker
                        .as_ref()
                        .unwrap()
                        .phase
                        .focus_handle(c)
                        .is_focused(w)
                );
                assert!(s.in_memory.is_none());
                let d=s.document.editable().unwrap();
                let Node::Action{action,..}=d.selected_node().unwrap() else{panic!("exact saved Set")};
                let (entry,field,_)=file_form::saved_set_text_literal_check(action,d.document().variables()).unwrap();
                assert!(matches!(&s.picker.as_ref().unwrap().phase,crate::studio::Phase::Bindings(form) if form.editing()));
                assert_eq!(entry.id,"var.set");
                assert_eq!(field.role,lensweft_catalog::Role::Input);
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("-");
            draw(test);
            assert_eq!(studio.read_with(test, snapshot), before);
            click(test, "commit-insert");
            draw(test);
            let repaired = studio.read_with(test, snapshot);
            let mut expected = wire.clone();
            expected["revision"] = json!(2);
            expected["body"][0]["inputs"]["value"]["value"]["value"] = json!("-");
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&repaired.0).unwrap(),
                expected
            );
            assert_eq!(repaired.1, before.1 + 1);
            assert_eq!(repaired.2, before.2);
            click(test, "runtime-v1-check-again");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-go-to-field").is_none());
            assert!(test.debug_bounds("runtime-v1-submit").is_some());
            assert_eq!(studio.read_with(test, snapshot), repaired);
            test.simulate_keystrokes("escape");
            draw(test);
            // Exact UTF-8 boundary must not become a false field refusal.
            let mut exact = wire.clone();
            exact["body"][0]["inputs"]["value"]["value"]["value"] =
                json!("é".repeat(MAX_TEXT_BYTES / 2));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&exact).unwrap()).unwrap()
            else {
                panic!("exact authored bound")
            };
            studio.update_in(test, |s, w, c| {
                s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
                w.focus(&s.focus, c);
                c.notify();
            });
            draw(test);
            test.simulate_keystrokes("ctrl-f5");
            draw(test);
            assert!(test.debug_bounds("runtime-v1-go-to-field").is_none());
            // The same button is Stop while this large value is still running.
            studio.read_with(test, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                assert!(panel.active.is_some(), "{:?}", panel.execution_status(s));
            });
            assert_eq!(
                studio.read_with(test, |s, _| s.in_memory_generation),
                before.2 + 1,
                "nothing to ask, so Run starts"
            );
        }
    }
}
