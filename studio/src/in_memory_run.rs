//! Native Studio owner of an admitted effect-free Runtime V1 visit.
use super::{dropped_run::GivenFiles, *};
use crate::catalog::Msg;
use gpui::Modifiers;
use lensweft_editor::{Scalar, Scope};
use lensweft_runtime::{
    run_control::RunIdentity,
    runtime_v1::{self, Host, Phase, Request, RunKey, RunReport, StepUpdate, Value},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::{
    num::NonZeroU64,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[path = "run_summary.rs"]
pub(super) mod run_summary;

#[path = "run_files.rs"]
pub(super) mod files;

#[path = "run_pause.rs"]
mod pause;

#[path = "run_progress.rs"]
mod progress;

#[path = "stepping.rs"]
mod stepping;

#[path = "run_questions.rs"]
mod questions;
use questions::RunInput;
pub(super) use questions::pressed;

#[path = "in_memory_run_entry.rs"]
mod entry;

pub(super) const TEXT_TOO_LONG: Msg =
    Msg::Source("This text is too long.", "Đoạn chữ này quá dài.");

impl RunInput {
    fn parse(&self, c: &App) -> Result<Value, Msg> {
        answered(self.ty, self.field.read(c).value())
    }
}

fn kind_name(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Text => "Text",
        Scalar::Boolean => "Boolean",
        Scalar::Integer => "Integer",
        Scalar::Date => "Date",
        _ => unreachable!("unsupported declaration"),
    }
}

/// The value that these letters stand for, or what is wrong with them.
pub(super) fn answered(ty: Scalar, raw: &str) -> Result<Value, Msg> {
    match ty {
        Scalar::Text if raw.len() <= lensweft_runtime::portable_text::MAX_TEXT_BYTES => {
            Ok(Value::Text(raw.into()))
        }
        Scalar::Text => Err(TEXT_TOO_LONG),
        Scalar::Boolean => raw
            .parse()
            .map(Value::Boolean)
            .map_err(|_| Msg::Source("Choose Yes or No.", "Chọn Có hoặc Không.")),
        Scalar::Integer => raw.parse().map(Value::Integer).map_err(|_| {
            Msg::Source(
                "Enter a whole number, like 25.",
                "Nhập số nguyên, ví dụ 25.",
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

/// How far a run goes, and whether it waits on its way.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Reach {
    All,
    /// Nothing after this step runs.
    UpTo(Id),
    /// It waits before every step.
    StepByStep,
}

impl Reach {
    fn python_mode(&self) -> runtime_v1::PythonMode {
        match self {
            Self::All | Self::StepByStep => runtime_v1::PythonMode::Whole,
            Self::UpTo(id) => runtime_v1::PythonMode::UpTo(id.clone()),
        }
    }
}

/// How a run of a part of the workflow ended.
struct Part {
    reached: bool,
    rounds: Vec<(Id, usize)>,
}

struct Completed {
    record: Option<entry::ProvisionalRecord>,
    report: RunReport,
    part: Option<Part>,
    python_failure: Option<runtime_v1::PythonFailure>,
}

struct Consent {
    python: Option<python_run::Run>,
    web: Option<web_run::WebRun>,
}

struct RunWire {
    catalog: Vec<lensweft_connections::SavedConnection>,
    snapshot: lensweft_editor::workflow::WireSnapshot,
    bytes: Arc<Vec<u8>>,
    hash: [u8; 32],
}

pub(super) struct Panel {
    run_wire: Option<Box<RunWire>>,
    pin: DraftPin,
    reach: Reach,
    /// The keyboard was in Results, which are made anew.
    in_results: bool,
    origin: FocusHandle,
    launch: FocusHandle,
    back: FocusHandle,
    setup_scroll: ScrollHandle,
    close: FocusHandle,
    calendar: Option<questions::Calendar>,
    inputs: Vec<RunInput>,
    /// Not asked: the workflow has a value for each of these.
    saved: Vec<(Id, String)>,
    files: files::Files,
    /// Run was pressed while a file was still being opened.
    starts: bool,
    validate_inputs: bool,
    unsupported_inputs: bool,
    /// When it opened. The second of two quick presses on Run was not for what
    /// it asks: nobody has read that yet.
    opened: Instant,
    #[cfg(test)]
    hold_terminal_delivery: Rc<std::cell::Cell<bool>>,
    #[cfg(test)]
    terminal_sent: Arc<std::sync::atomic::AtomicBool>,
    #[cfg(test)]
    observation_batch_limit: Rc<std::cell::Cell<usize>>,
    #[cfg(test)]
    worker_pause: Rc<RefCell<Option<progress::WorkerPause>>>,
    pending_consent: Option<Rc<()>>,
    loading_connections: bool,
    active: Option<Active>,
}

/// Single presentation projection of the current RunVisit. No inferred
/// progress, terminal outcome, or authority is created by the Designer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExecutionStatus {
    Setup,
    UnsupportedInputs,
    Checking,
    Running,
    Waiting,
    Paused,
    AwaitingReport,
    Stopping,
    Disconnected,
    Uncertain,
    Succeeded,
    Rejected,
    BusinessException,
    Failed,
    WorkflowStopped,
    Stopped,
    Cancelled,
    TimedOut,
}

impl ExecutionStatus {
    /// How a run ended.
    pub(super) fn ended(terminal: runtime_v1::Terminal) -> Self {
        match terminal {
            runtime_v1::Terminal::Succeeded => Self::Succeeded,
            runtime_v1::Terminal::Rejected(_) => Self::Rejected,
            runtime_v1::Terminal::Failed(runtime_v1::Failure::BusinessException) => {
                Self::BusinessException
            }
            runtime_v1::Terminal::Failed(_) => Self::Failed,
            runtime_v1::Terminal::WorkflowStopped => Self::WorkflowStopped,
            runtime_v1::Terminal::Stopped => Self::Stopped,
            runtime_v1::Terminal::Cancelled => Self::Cancelled,
            runtime_v1::Terminal::TimedOut => Self::TimedOut,
        }
    }

    pub(super) fn label(self, locale: Locale) -> &'static str {
        let (en, vi) = match self {
            Self::Setup => ("Run setup", "Thiết lập lượt chạy"),
            Self::UnsupportedInputs => ("Check input declarations", "Kiểm tra khai báo đầu vào"),
            Self::Checking => ("Checking…", "Đang kiểm tra…"),
            Self::Running => ("Running", "Đang chạy"),
            Self::Waiting => ("Waiting", "Đang chờ"),
            Self::Paused => ("Paused", "Đã tạm dừng"),
            Self::AwaitingReport => ("Waiting for final report", "Đang chờ kết quả cuối"),
            Self::Stopping => ("Stopping…", "Đang dừng…"),
            Self::Disconnected => ("No final report received", "Chưa nhận kết quả cuối"),
            Self::Uncertain => ("Outcome uncertain", "Kết quả chưa xác định"),
            Self::Succeeded => ("Succeeded", "Thành công"),
            Self::Rejected => ("Did not start", "Chưa chạy được"),
            Self::BusinessException => {
                ("Ended: business exception", "Kết thúc: ngoại lệ nghiệp vụ")
            }
            Self::Failed => ("Failed", "Thất bại"),
            Self::WorkflowStopped => ("Stopped by workflow", "Quy trình tự dừng"),
            Self::Stopped => ("Stopped", "Đã dừng"),
            Self::Cancelled => ("Cancelled", "Đã hủy"),
            Self::TimedOut => ("Timed out", "Hết thời gian"),
        };
        locale.label(Msg::Source(en, vi))
    }
    pub(super) fn tone(self, theme: Theme) -> u32 {
        match self {
            Self::Succeeded => theme.success,
            Self::Failed | Self::Rejected | Self::TimedOut | Self::BusinessException => {
                theme.danger
            }
            Self::UnsupportedInputs | Self::Stopping | Self::Disconnected | Self::Uncertain => {
                theme.warning
            }
            Self::Checking | Self::Running | Self::Waiting | Self::AwaitingReport => theme.ink,
            Self::Paused => theme.ink,
            Self::Setup | Self::WorkflowStopped | Self::Stopped | Self::Cancelled => theme.muted,
        }
    }
    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Succeeded => Icon::Check,
            Self::Failed | Self::Rejected | Self::TimedOut => Icon::Close,
            Self::UnsupportedInputs
            | Self::Stopping
            | Self::Disconnected
            | Self::Uncertain
            | Self::BusinessException => Icon::Warning,
            Self::WorkflowStopped | Self::Stopped | Self::Cancelled => Icon::Stop,
            Self::Setup => Icon::Start,
            Self::Checking | Self::Running | Self::Waiting | Self::AwaitingReport => Icon::Clock,
            Self::Paused => Icon::Pause,
        }
    }
    /// What to know while the run is prepared or goes on.
    fn detail(self, locale: Locale) -> Option<&'static str> {
        let (en, vi) = match self {
            Self::Stopping => (
                "The run ends as soon as it can.",
                "Lượt chạy sẽ kết thúc sớm nhất có thể.",
            ),
            Self::Checking
            | Self::Running
            | Self::Waiting
            | Self::AwaitingReport
            | Self::Paused => (
                "You can edit again when the run ends.",
                "Bạn sửa tiếp được khi lượt chạy kết thúc.",
            ),
            Self::Setup => (
                "Values stay in this run. The draft does not change.",
                "Giá trị chỉ dùng trong lượt chạy này. Bản nháp không đổi.",
            ),
            _ => return None,
        };
        Some(locale.label(Msg::Source(en, vi)))
    }
}

fn consent_changed(has_python: bool) -> Msg {
    if has_python {
        python_run::CHANGED
    } else {
        web_run::CHANGED
    }
}

impl Panel {
    fn holds_consent(&self, ticket: &Rc<()>) -> bool {
        self.pending_consent
            .as_ref()
            .is_some_and(|held| Rc::ptr_eq(held, ticket))
    }

    /// Its own Run. No other setup has the same one.
    pub(super) fn launch(&self) -> &FocusHandle {
        &self.launch
    }

    /// Run was pressed, and it starts when the files are open.
    pub(super) fn is_pressed(&self) -> bool {
        self.starts
    }

    pub(super) fn is_running(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn opens_files(&self) -> bool {
        self.files.opening().next().is_some()
    }

    /// Nothing is left to ask or to say, and it does not run yet.
    pub(super) fn can_start(&self) -> bool {
        self.active.is_none() && self.files.all_chosen() && !self.files.has_news()
    }

    /// Its worker waits after the first event, until the test lets it go on.
    #[cfg(test)]
    pub(super) fn hold(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        *self.worker_pause.borrow_mut() = Some(progress::WorkerPause {
            after: 0,
            reached,
            resume: worker_resume,
        });
        (worker_reached, resume)
    }

    fn just_opened(&self, c: &App) -> bool {
        second_press(self.opened, c)
    }

    /// What can take the keyboard here when its control went away.
    pub(super) fn key_stops(&self) -> [&FocusHandle; 3] {
        [&self.launch, &self.back, &self.close]
    }

    pub(super) fn execution_status(&self, studio: &Studio) -> Option<ExecutionStatus> {
        use ExecutionStatus::*;
        if !self.current(studio) {
            return None;
        }
        let Some(active) = &self.active else {
            return Some(if self.unsupported_inputs {
                UnsupportedInputs
            } else {
                Setup
            });
        };
        Some(if active.disconnected && (active.python || active.web) {
            Uncertain
        } else if active.disconnected {
            Disconnected
        } else if active.requested_stop {
            Stopping
        } else if active.waits_before().is_some() {
            Paused
        } else if active.waiting.is_some() {
            Waiting
        } else if active.progress.ended() {
            AwaitingReport
        } else if active.progress.latest().is_some() {
            Running
        } else {
            Checking
        })
    }
    /// Whether the run has begun, and not only its setup.
    pub(super) fn runs(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn current(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
    }

    /// While running, a loop that has not reached an item yet has no number of
    /// its own; its card must not show the number of the loop around it.
    pub(super) fn loop_reported(&self, node: &Id) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.progress.loops.has(node))
    }

    pub(super) fn loop_progress(&self, studio: &Studio, node: &Id) -> Option<String> {
        let active = self.active.as_ref().filter(|_| self.current(studio))?;
        if active.disconnected {
            return None;
        }
        let loops = loop_progress::loops_around(studio.document.editable()?, node);
        loop_progress::text(&active.progress.loops.of(&loops), studio.locale)
    }
}

struct Active {
    visit: in_memory_run_visit::RunVisit,
    receipt: in_memory_run_visit::Receipt,
    workflow: Id,
    revision: u64,
    identity: RunIdentity,
    /// The steps, and what each of them has reported.
    progress: progress::Progress,
    last_card_event: Option<usize>,
    card_starts: HashMap<Id, Duration>,
    card_times: HashMap<Id, Duration>,
    stepping: Option<stepping::Stepping>,
    pause: pause::Pause,
    /// The wait on screen and its whole seconds left.
    waiting: Option<(Id, u64)>,
    sent_inputs: Vec<run_results::SentInput>,
    files: GivenFiles,
    entry: entry::Entry,
    /// The setup asked for nothing, so Run again starts at once.
    requested_stop: bool,
    /// When Stop was pressed. "Close without a result" comes in its place.
    stopped_at: Option<Instant>,
    disconnected: bool,
    python: bool,
    web: bool,
    started: Instant,
}

/// The mark of a step during a run: it runs now, or it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunningMark {
    /// The run waits before it, for the user.
    Next,
    Now,
    Done,
    /// It failed inside a Try, which goes on another way.
    Failed,
}

impl RunningMark {
    pub(super) fn label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Next => Msg::Source("Comes next", "Bước kế tiếp"),
            Self::Now => Msg::Source("Running", "Đang chạy"),
            Self::Done => Msg::Source("Completed", "Đã xong"),
            Self::Failed => progress::FAILED,
        })
    }

    pub(super) fn glyph(self, theme: Theme) -> (Icon, u32) {
        match self {
            Self::Next => (Icon::Pause, theme.accent),
            Self::Now => (Icon::Start, theme.ink),
            Self::Done => (Icon::Check, theme.success),
            Self::Failed => (Icon::Warning, theme.danger),
        }
    }
}

/// Whether a press now can still belong to the one at `first`.
fn second_press(first: Instant, c: &App) -> bool {
    c.background_executor().now().duration_since(first) < SECOND_PRESS
}

/// As long as two quick presses of one key take.
const SECOND_PRESS: Duration = Duration::from_millis(500);

/// The longest that Windows waits before it repeats a key is a second.
const KEY_REPEATS: Duration = Duration::from_millis(1100);

/// The last time that Ctrl+F5 came. Letting it go forgets this.
#[derive(Clone, Copy)]
pub(super) struct RunPress {
    at: Instant,
    refused: bool,
}

pub(super) const EXECUTION_SLOT_WIDTH: f32 = 112.;
/// The arrow with the other ways to run, a part of the slot beside Run.
pub(super) const RUN_ARROW: f32 = 24.;
pub(super) const TINY_SLOT_WIDTH: f32 = 40.;

/// Every variable that a step in here reads.
pub(super) fn referenced(nodes: &[Node]) -> std::collections::HashSet<Id> {
    let mut references = std::collections::HashSet::new();
    let mut pending: Vec<_> = nodes.iter().collect();
    while let Some(node) = pending.pop() {
        references.extend(reads(node));
        pending.extend(node.arms().flat_map(|(_, nodes)| nodes));
    }
    references
}

/// What this step reads itself, without the steps in it.
pub(super) fn reads(node: &Node) -> Vec<Id> {
    match node {
        Node::Action {
            action: Action::Catalog(action),
            ..
        } => {
            let inputs = action.bindings().inputs.values();
            let inputs = inputs.filter_map(|value| match value {
                lensweft_editor::Input::Variable(id) => Some(id.clone()),
                _ => None,
            });
            let rules = action.rule_variables().into_iter();
            inputs.chain(rules.map(|(id, _)| id)).collect()
        }
        Node::IfV2 { condition, .. } => condition.variables().into_iter().cloned().collect(),
        Node::ForEach { items, .. } => vec![items.clone()],
        Node::Call { inputs, .. } => inputs
            .values()
            .flat_map(lensweft_editor::Input::call_sources)
            .cloned()
            .collect(),
        Node::Control { .. } | Node::Action { .. } | Node::If { .. } | Node::Try { .. } => {
            Vec::new()
        }
    }
}

impl Studio {
    pub(super) fn toolbar_stop_available(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            panel.current(self)
                && panel
                    .active
                    .as_ref()
                    .is_some_and(|active| !active.requested_stop && !active.disconnected)
        })
    }

    fn invoke_toolbar_stop(
        &mut self,
        identity: RunIdentity,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.runtime_run_trigger.is_rendered(w)
            || !self.toolbar_stop_available()
            || !self.in_memory.as_ref().is_some_and(|panel| {
                panel
                    .active
                    .as_ref()
                    .is_some_and(|a| a.identity == identity)
            })
        {
            return;
        }
        self.stop_in_memory(w, c);
    }

    /// Share the progress clock, including its delay for very short runs.
    pub(super) fn toolbar_run_time(&self) -> Option<String> {
        let panel = self.in_memory.as_ref().filter(|p| p.current(self))?;
        let active = panel.active.as_ref()?;
        (active.progress.shown && !active.disconnected && active.waits_before().is_none())
            .then(|| active.progress.time())
    }

    pub(super) fn toolbar_stop_control(
        &self,
        (height, tiny): (f32, bool),
        theme: Theme,
        c: &Context<Self>,
    ) -> Option<AnyElement> {
        // Exactly as large as Run, whose place it takes.
        let slot = if tiny {
            TINY_SLOT_WIDTH
        } else {
            EXECUTION_SLOT_WIDTH
        };
        let panel = self.in_memory.as_ref()?;
        if !panel.current(self) {
            return None;
        }
        let active = panel.active.as_ref()?;
        if active.disconnected {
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
                    .w(px(slot))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(theme.selection))
                    .text_color(rgb(theme.muted))
                    .when_else(
                        tiny,
                        |slot| slot.child(Icon::Stop.glyph(theme.muted)),
                        |slot| slot.child(label),
                    )
                    .into_any_element(),
            );
        }
        let label = self.locale.label(Msg::Source("Stop", "Dừng"));
        let title = self
            .locale
            .label(Msg::Source("Stop · Shift+F5", "Dừng · Shift+F5"));
        let identity = active.identity;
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
            .when(active.web, |button| {
                button.aria_description(self.locale.label(web_run::STOP_NOTICE))
            })
            .tooltip(super::commands::tip(
                theme,
                if active.web {
                    self.locale.label(web_run::STOP_NOTICE)
                } else {
                    title
                },
            ))
            .h(px(height))
            .w(px(slot))
            .flex_none()
            .justify_center()
            .border_1()
            .border_color(rgb(theme.danger))
            .text_color(rgb(theme.danger))
            .child(Icon::Stop.glyph(theme.danger))
            .when(!tiny, |stop| stop.child(label))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(c.listener(move |s, event: &gpui::ClickEvent, w, c| {
                // The second half of a double click on Run lands here, and a key
                // clicks once more when it is let go.
                if event.click_count() < 2 && !(event.is_keyboard() && s.run_just_began(c)) {
                    s.invoke_toolbar_stop(identity, w, c);
                }
            }))
            .on_key_down(c.listener(move |s, event: &KeyDownEvent, w, c| {
                let (key, held) = (&event.keystroke, event.is_held);
                let stop = key.modifiers == Modifiers::shift() && key.key == "f5";
                let press =
                    key.modifiers == Modifiers::default() && matches!(&*key.key, "enter" | "space");
                if held || !(stop || press) {
                    return;
                }
                if stop || !s.run_just_began(c) {
                    s.invoke_toolbar_stop(identity, w, c);
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .into_any_element(),
        )
    }

    #[cfg(test)]
    pub(super) fn disconnect_held_run(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let a = self.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let (receipt, run) = (a.receipt.clone(), a.identity.run);
        assert!(!self.apply_in_memory_observation(&receipt, run, (vec![], 0), (None, true), w, c));
    }

    /// Start a run whose report waits until `let_run_end`.
    #[cfg(test)]
    pub(super) fn run_and_hold(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.open_in_memory(None, w, c);
        let panel = self.in_memory.as_ref().expect("the run is prepared");
        panel.hold_terminal_delivery.set(true);
        self.start_in_memory(w, c);
    }

    #[cfg(test)]
    pub(super) fn hold_answer(&mut self, input: run_results::SentInput) {
        self.in_memory
            .as_mut()
            .unwrap()
            .active
            .as_mut()
            .unwrap()
            .sent_inputs
            .push(input);
    }

    #[cfg(test)]
    pub(super) fn terminal_sent(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            panel
                .terminal_sent
                .load(std::sync::atomic::Ordering::Acquire)
        })
    }

    #[cfg(test)]
    pub(super) fn let_run_end(&self) {
        let panel = self.in_memory.as_ref().expect("a run is on");
        panel.hold_terminal_delivery.set(false);
    }

    /// Even a lost worker owns the canvas until its panel closes.
    pub(super) fn canvas_run_active(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|p| p.active.is_some())
    }

    /// A run is on, and it will still give its report.
    pub(super) fn run_goes_on(&self) -> bool {
        let active = self.in_memory.as_ref().and_then(|p| p.active.as_ref());
        active.is_some_and(|active| !active.disconnected)
    }

    /// The run takes long enough that its progress is on the screen.
    pub(super) fn run_progress_shows(&self) -> bool {
        self.run_goes_on() && self.progress_beside()
    }

    /// A short run changes nothing on the bar but Run.
    pub(super) fn run_is_brief(&self) -> bool {
        self.run_goes_on() && !self.progress_beside()
    }

    /// Keep the previous Results visible during a regular run in a tall window.
    pub(super) fn run_on_page(&self) -> bool {
        // Step by step goes along the flowchart.
        let leaves = |active: &Active| {
            active.disconnected || active.requested_stop || active.stepping.is_some()
        };
        let active = self.in_memory.as_ref().and_then(|p| p.active.as_ref());
        self.results_sheet().is_some() && !active.is_some_and(leaves)
    }

    /// What the last run gave keeps its place while the next one is prepared
    /// and while it is on.
    pub(super) fn run_body(
        &self,
        shell: &Shell,
        theme: Theme,
        w: &Window,
        c: &Context<Self>,
    ) -> Div {
        self.workbench_body(shell, theme, w, c)
    }

    pub(super) fn run_terminal_mark(&self, node: &Id) -> Option<run_summary::TerminalMark> {
        self.results_summary()?.terminal_mark(node)
    }

    /// The branch that a condition took in the run that is over.
    pub(super) fn run_taken_branch(&self, node: &Id) -> Option<lensweft_editor::Branch> {
        self.results_summary()?.taken(node)
    }

    /// The mark of a step while a run is on.
    pub(super) fn running_mark(&self, node: &Id) -> Option<RunningMark> {
        let panel = self.in_memory.as_ref().filter(|p| p.current(self))?;
        let active = panel.active.as_ref().filter(|a| !a.disconnected)?;
        if active.waits_before() == Some(node) {
            return Some(RunningMark::Next);
        }
        match active.progress.stage(node)? {
            progress::Stage::Now => Some(RunningMark::Now),
            progress::Stage::Done => Some(RunningMark::Done),
            progress::Stage::Failed => Some(RunningMark::Failed),
            progress::Stage::Waiting | progress::Stage::NotNeeded | progress::Stage::Unknown => {
                None
            }
        }
    }

    pub(super) fn can_open_in_memory(&self, c: &App) -> bool {
        self.in_memory.is_none()
            && !self.python_trial
            && !self.blocked(c)
            && self.document.editable().is_some()
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.debugger.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.smart_layout_preview.is_none()
    }

    #[cfg(test)]
    pub(super) fn open_in_memory(
        &mut self,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.open_run(Reach::All, view_pin, None, w, c);
    }

    fn open_run(
        &mut self,
        reach: Reach,
        view_pin: Option<&DraftPin>,
        given: Option<&GivenFiles>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !w.is_window_active()
            || !self.can_open_in_memory(c)
            || view_pin.is_some_and(|pin| !pin.matches(self))
        {
            return;
        }
        // The runtime cuts the workflow in the same way.
        let part = match &reach {
            Reach::UpTo(step) => {
                let draft = self.document.editable();
                let Some(part) = draft.and_then(|draft| draft.document().up_to(step)) else {
                    return;
                };
                Some(part)
            }
            Reach::All | Reach::StepByStep => None,
        };
        // What stops it is shown where it can be fixed.
        if self.check_holds_run(part.as_ref(), w, c) {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let draft = self.document.editable().expect("checked editable draft");
        // Discover the actual referenced declarations, not every declared input.
        // This is a presentation hint only: the coordinator still exclusively
        // admits the operation, its bindings, limits and both syntactic arms.
        let document = part.as_ref().unwrap_or(draft.document());
        let references = referenced(document.body());
        let (files, restore) = files::Files::with_choices(
            draft,
            document,
            self.locale,
            c,
            given.map_or(
                files::Known::Chosen(&self.read_file_choices),
                files::Known::Given,
            ),
        );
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
        let is_saved =
            |var: &&lensweft_editor::Variable| draft.document().saved_value(&var.id).is_some();
        let saved = referenced.iter().copied().filter(is_saved);
        let saved = saved.map(|var| (var.id.clone(), file_form::variable_label(var, &names)));
        let saved: Vec<_> = saved.collect();
        let inputs: Vec<_> = if unsupported_inputs {
            Vec::new()
        } else {
            referenced
                .into_iter()
                .filter(|var| !is_saved(var))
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
                    let before = self.last_answers.get(&var.id);
                    let before = before.filter(|(ty, _)| *ty == var.ty);
                    let before = before.map(|(_, answer)| answer.clone());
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
                        .with_offered_value(before.as_deref().unwrap_or_default())
                    });
                    let watch = TextInput::observe_committed_changes(&field, c, |s, cx| {
                        s.follow_typed_day(cx);
                        cx.notify();
                    });
                    RunInput {
                        id: var.id.clone(),
                        name: file_form::variable_label(var, &names),
                        ty: var.ty,
                        field,
                        before,
                        choice: std::array::from_fn(|_| c.focus_handle().tab_stop(true)),
                        day: std::array::from_fn(|_| c.focus_handle().tab_stop(true)),
                        _watch: watch,
                    }
                })
                .collect()
        };
        let launch = c.focus_handle().tab_stop(true);
        let back = c.focus_handle().tab_stop(true);
        let focused = inputs
            .first()
            .map(|input| input.first_focus(c))
            .or_else(|| files.first_focus())
            .unwrap_or_else(|| {
                if unsupported_inputs {
                    back.clone()
                } else {
                    launch.clone()
                }
            });
        self.in_memory = Some(Panel {
            run_wire: None,
            pin,
            reach,
            in_results: self.sheet.panel.contains_focused(w, c),
            origin: w.focused(c).unwrap_or_else(|| self.focus.clone()),
            launch,
            back,
            setup_scroll: ScrollHandle::new(),
            close: c.focus_handle().tab_stop(true),
            calendar: None,
            inputs,
            saved,
            files,
            starts: false,
            validate_inputs: false,
            unsupported_inputs,
            opened: c.background_executor().now(),
            #[cfg(test)]
            hold_terminal_delivery: Rc::new(std::cell::Cell::new(false)),
            #[cfg(test)]
            terminal_sent: Arc::default(),
            #[cfg(test)]
            observation_batch_limit: Rc::new(std::cell::Cell::new(usize::MAX)),
            #[cfg(test)]
            worker_pause: Rc::default(),
            pending_consent: None,
            loading_connections: false,
            active: None,
        });
        w.focus(&focused, c);
        self.restore_run_files(restore, w, c);
        c.notify();
    }

    /// Ctrl+F5. While it is held down it comes again and again, and that is one
    /// run: from the first repeat, which can be a second away, to the last.
    pub(super) fn run_key(&mut self, reach: Reach, w: &mut Window, c: &mut Context<Self>) {
        let now = c.background_executor().now();
        let repeats = self.run_key.is_some_and(|last| {
            let ran = last.refused || self.run_ended().is_some_and(|ended| ended >= last.at);
            ran && now.duration_since(last.at) < KEY_REPEATS
        });
        let refused = repeats || self.stop_was_just_here(c);
        self.run_key = Some(RunPress { at: now, refused });
        if !refused && self.leave_inline(w, c) {
            self.run_as(reach, None, w, c);
        }
    }

    /// F10 starts step by step, and then goes on to the next step. A key that
    /// is held down goes one step only.
    pub(super) fn step_key(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if !self.stepping_shows() {
            self.run_key(Reach::StepByStep, w, c);
            return;
        }
        let now = c.background_executor().now();
        let held = { self.run_key }.is_some_and(|last| now.duration_since(last.at) < KEY_REPEATS);
        self.run_key = Some(RunPress {
            at: now,
            refused: held,
        });
        if !held {
            self.step_on(false, w, c);
        }
    }

    /// F5 at a stop goes on up to the next mark. The key that started the run
    /// can still be down at the first one.
    pub(super) fn go_on_key(&mut self, w: &mut Window, c: &mut Context<Self>) {
        let now = c.background_executor().now();
        let held = { self.run_key }.is_some_and(|last| now.duration_since(last.at) < KEY_REPEATS);
        let refused = self.run_key.is_some_and(|last| last.refused);
        self.run_key = Some(RunPress { at: now, refused });
        if !held && self.stepping_shows() {
            self.step_on(true, w, c);
        }
    }

    /// F10 while something runs: it goes on from a stop, and never starts a
    /// run. The key that started it can still be down at the first stop.
    pub(super) fn step_key_in_run(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.stepping_shows() {
            self.step_key(w, c);
        } else if let Some(last) = self.run_key.as_mut() {
            last.at = c.background_executor().now();
        }
    }

    /// The one step that a run can end after.
    pub(super) fn run_target(&self) -> Option<Id> {
        let draft = self.document.editable()?;
        let step = draft.selected.clone().filter(|_| !self.has_step_group())?;
        draft.node(&step).is_some().then_some(step)
    }

    pub(super) fn run_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if matches!(&*event.keystroke.key, "f5" | "f10") {
            self.run_key = None;
        }
    }

    /// The user's Run: a workflow that asks for nothing starts at once. Any
    /// Input, file or finding keeps the setup open, so a grant is never implied.
    pub(super) fn run_in_memory(
        &mut self,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.run_as(Reach::All, view_pin, w, c);
    }

    pub(super) fn run_as(
        &mut self,
        reach: Reach,
        view_pin: Option<&DraftPin>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.run_with(reach, view_pin, None, w, c);
    }

    /// `given`: the files that it goes on with, not those that the steps name.
    pub(super) fn run_with(
        &mut self,
        reach: Reach,
        view_pin: Option<&DraftPin>,
        given: Option<&GivenFiles>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // Every way in waits after a run, or the second half of a double press
        // would run a short workflow twice and lose its first results.
        if self.in_memory.is_some() || self.stop_was_just_here(c) {
            return;
        }
        if view_pin.is_some_and(|pin| !pin.matches(self)) {
            return;
        }
        // What stands in the form of a step is part of what runs, whatever
        // started it. What cannot be kept holds the run, and the form says why.
        if !self.leave_inline(w, c) {
            return;
        }
        // Another run takes the place of one that was allowed before.
        self.unasked = None;
        // A name that is still being written is part of what runs. Kept after
        // the start it would be an edit, and an edit ends the run.
        self.finish_step_name(true, w, c);
        if self.step_name.is_some() || self.saved_value_holds(w, c) {
            return;
        }
        let same = view_pin.filter(|pin| pin.matches(self));
        self.open_run(reach, same, given, w, c);
        if self.in_memory.as_ref().is_some_and(|panel| {
            panel.active.is_none() && panel.inputs.is_empty() && panel.files.is_empty()
        }) {
            // Refuses by itself while a finding or an unsupported Input is open.
            self.start_in_memory(w, c);
        }
    }

    fn close_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.unasked = None;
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
            // What was in the view Results went when the run began.
            if self.sheet.results && self.results.is_none() {
                self.visit_run_list(c);
            }
            c.notify();
        }
    }

    fn invoke_in_memory_run(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self.in_memory.as_ref().is_some_and(|panel| {
                panel.current(self)
                    && &panel.launch == painted
                    && panel.active.is_none()
                    && !panel.unsupported_inputs
                    && panel.pending_consent.is_none()
                    && !panel.just_opened(c)
            });
        if valid {
            self.start_in_memory(w, c);
        }
    }

    /// Whether a view tab or Home may close this visit: never while work runs.
    pub(super) fn can_leave_run(&self) -> bool {
        self.in_memory.as_ref().is_some_and(|panel| {
            let active = panel.active.as_ref();
            panel.current(self) && active.is_none_or(|active| active.disconnected)
        })
    }

    pub(super) fn leave_run(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if w.is_window_active() && self.can_leave_run() {
            self.close_in_memory(w, c);
        }
    }

    fn invoke_in_memory_back(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let valid = w.is_window_active()
            && painted.is_rendered(w)
            && self
                .in_memory
                .as_ref()
                .is_some_and(|panel| panel.current(self) && &panel.back == painted);
        if valid {
            self.close_in_memory(w, c);
        }
    }

    /// Callers prove the painted control first: the setup's own Run.
    pub(super) fn start_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.start_confirmed_in_memory(None, w, c);
    }

    /// A press on Run waits for the files that were being opened then. It is
    /// used up by them, whether they are what was chosen or not.
    pub(super) fn settle_pressed_run(&mut self, w: &mut Window, c: &mut Context<Self>) -> bool {
        let waits = self.in_memory.as_mut().filter(|panel| panel.starts);
        let Some(panel) = waits else {
            return false;
        };
        if panel.opens_files() {
            return true;
        }
        panel.starts = false;
        if panel.can_start() {
            self.start_in_memory(w, c);
        } else if let Some((row, focus)) = panel.files.missing() {
            panel.setup_scroll.scroll_to_item(panel.inputs.len() + row);
            w.focus(&focus, c);
        }
        c.notify();
        true
    }

    fn start_confirmed_in_memory(
        &mut self,
        consent: Option<Consent>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.unasked = None;
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if panel.active.is_some()
            || panel.pending_consent.is_some()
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
                w.focus(&input.first_focus(c), c);
                self.in_memory = Some(panel);
                c.notify();
                return;
            };
            sent_inputs.push(run_results::SentInput::capture(
                input.id.clone(),
                &input.name,
                kind_name(input.ty),
                input.field.read(c).value(),
            ));
            inputs.insert(input.id.clone(), value);
        }
        if panel.files.only_opens() {
            panel.starts = true;
            self.in_memory = Some(panel);
            c.notify();
            return;
        }
        if let Some((row, focus)) = panel.files.missing() {
            panel.setup_scroll.scroll_to_item(panel.inputs.len() + row);
            w.focus(&focus, c);
            self.in_memory = Some(panel);
            c.notify();
            return;
        }
        let draft = self.document.editable().expect("matching draft pin");
        let part = match &panel.reach {
            Reach::UpTo(step) => {
                let Some(part) = draft.document().up_to(step) else {
                    self.reject_run_setup(panel, python_run::CHANGED, w, c);
                    return;
                };
                Some(part)
            }
            Reach::All | Reach::StepByStep => None,
        };
        let document = part.as_ref().unwrap_or(draft.document());
        let has_python = python_run::contains(document);
        let web_needs = runtime_v1::web_needs(document);
        let (wire, hash) = if let Some(captured) = &panel.run_wire {
            if !captured.snapshot.matches(draft.workflow_draft()) {
                return self.reject_run_setup(panel, consent_changed(has_python), w, c);
            }
            (captured.bytes.clone(), captured.hash)
        } else if consent.is_some() {
            return self.reject_run_setup(panel, consent_changed(has_python), w, c);
        } else if has_python || !web_needs.is_empty() {
            self.capture_run_wire(
                panel,
                has_python,
                web_needs.iter().any(|n| n.connection.is_some()),
                w,
                c,
            );
            return;
        } else {
            let Ok(wire) = draft.portable_test_wire() else {
                self.in_memory = Some(panel);
                return;
            };
            let hash = Sha256::digest(&wire).into();
            (Arc::new(wire), hash)
        };
        for (id, name) in &panel.saved {
            // The pin says that this is still the workflow the setup is for.
            let value = draft
                .document()
                .saved_value(id)
                .expect("matching draft pin");
            let typed = data_page::saved::typed(value);
            let kind = kind_name(value.ty());
            sent_inputs.push(run_results::SentInput::capture(
                id.clone(),
                name,
                kind,
                &typed,
            ));
            inputs.insert(id.clone(), data_page::saved::for_a_run(value));
        }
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
        let key = RunKey {
            workflow_id: workflow.clone(),
            revision,
            revision_hash: hash,
            generation: next.get(),
        };
        let (python, web) = match consent {
            Some(consent)
                if consent.python.as_ref().map_or(!has_python, |run| {
                    has_python
                        && run.matches(
                            &panel.reach.python_mode(),
                            &key,
                            self.python_choice.selected.as_ref(),
                        )
                }) && consent
                    .web
                    .as_ref()
                    .map_or(web_needs.is_empty(), |run| run.matches(&key, &web_needs)) =>
            {
                (consent.python.map(python_run::Run::confirmed), consent.web)
            }
            Some(_) => {
                self.reject_run_setup(panel, consent_changed(has_python), w, c);
                return;
            }
            None if has_python || !web_needs.is_empty() => {
                let once = match (&panel.reach, &part) {
                    (Reach::UpTo(until), Some(part)) => runtime_v1::partial_ancestors(part, until),
                    _ => Vec::new(),
                };
                self.ask_run_consent(panel, key, has_python, (web_needs, once), w, c);
                return;
            }
            None => (None, None),
        };
        panel.run_wire = None;
        let Some((visit, receipt, control)) = in_memory_run_visit::RunVisit::capture(self, next)
        else {
            self.in_memory = Some(panel);
            return;
        };
        self.keep_answers(&panel, c);
        // A file of the allowed size takes seconds to read, sort and join.
        let seconds = if panel.files.is_empty() { 2 } else { 30 };
        // A whole run has a ceiling in addition to the runner's per-step limit.
        let seconds = if python.is_some() {
            seconds + u64::from(lensweft_editor::script::MAX_SECONDS)
        } else {
            seconds
        };
        let files = panel.files.used();
        let entry = entry::Entry::begin(&self.document, &panel.files);
        let (grants, chosen) = match panel.files.grant(key) {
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
        let reach = panel.reach.clone();
        let draft = self.document.editable().expect("matching draft pin");
        let marks = self.stop_marks(draft);
        let stepping = (reach == Reach::StepByStep || !marks.is_empty()).then(|| {
            let on = reach != Reach::StepByStep;
            stepping::Stepping::new(results::names(draft), (on, marks), c)
        });
        let walker = { stepping.as_ref() }.map(|stepping| stepping.walker(draft, self.locale));
        let gate = stepping.as_ref().map(stepping::Stepping::gate);
        let mut progress = progress::Progress::new(draft, part.as_ref(), self.locale, c);
        // It waits at once, so there is no short run that would blink.
        progress.shown = reach == Reach::StepByStep || python.is_some() || web.is_some();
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
        self.own_runs.begin(entry.started(), entry.workflow());
        let mut entry = entry.listed(self.run_log.as_ref().filter(|_| reach == Reach::All));
        let mut record = if python.is_some() {
            entry.begin_uncertain(crate::run_log::Error::PythonUncertain)
        } else if web.is_some() {
            entry.begin_uncertain(crate::run_log::Error::WebUncertain)
        } else {
            None
        };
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
            progress,
            stepping,
            pause,
            waiting: None,
            sent_inputs,
            files,
            // The history tells of whole runs, one after the other.
            entry,
            requested_stop: false,
            stopped_at: None,
            disconnected: false,
            python: python.is_some(),
            web: web.is_some(),
            last_card_event: None,
            card_starts: HashMap::new(),
            card_times: HashMap::new(),
            started: c.background_executor().now(),
        });
        // A step needs the flowchart, even when Results filled the window.
        // Keep the report and enlargement preference. show_ended_run reopens it.
        if reach == Reach::StepByStep {
            self.sheet.results = false;
        }
        // The last results stay to be read until the new ones are there.
        if let Some(results) = &mut self.results {
            results.older = true;
        }
        #[cfg(test)]
        let hold_terminal_delivery = panel.hold_terminal_delivery.clone();
        #[cfg(test)]
        let terminal_sent = panel.terminal_sent.clone();
        #[cfg(test)]
        let observation_batch_limit = panel.observation_batch_limit.clone();
        #[cfg(test)]
        let hold = panel.worker_pause.take();
        self.in_memory = Some(panel);
        // Run on the bar is Stop now, in the same place.
        w.focus(&self.runtime_run_trigger.clone(), c);
        c.notify();
        // The immutable wire and synthetic/user-provided values stay in memory.
        // The Runtime coordinator performs whole-document preflight before any step.
        // The report keeps every event as well, so this list is no larger.
        let (events, observations) = mpsc::channel();
        let (terminal, report) = mpsc::sync_channel(1);
        let deadline = Deadline::after(Duration::from_secs(seconds)).expect("valid fixed duration");
        let executor = c.background_executor().clone();
        // A test may hold the worker between two events. It then needs a real
        // thread, because TestApp runs background tasks on the test's own.
        #[cfg(test)]
        let held = hold.is_some();
        #[cfg(not(test))]
        let held = false;
        // A person can look at a stop for an hour. That must not take one of
        // the threads that everything else in the background shares.
        let threaded = held || walker.is_some() || python.is_some() || web.is_some();
        let worker = move || {
            if let Some(record) = &mut record {
                record.before_dispatch();
            }
            let request = Request {
                workflow: &wire,
                workflow_id: &workflow,
                revision,
                revision_hash: hash,
                generation: next.get(),
                inputs: &inputs,
                control: &control,
                deadline,
            };
            let stopped = || control.check().is_err();
            let web_host = web.as_ref().and_then(|web| web.host(&stopped));
            let host = Host {
                columns: &columns,
                files: &grants,
                today: crate::today::today(),
                person: None,
                web: web_host
                    .as_ref()
                    .map(|host| host as &dyn runtime_v1::WebHost),
                script: crate::script::runner(),
                stepper: { walker.as_ref() }.map(|walker| walker as &dyn runtime_v1::Stepper),
            };
            let deliver = |update: StepUpdate| {
                #[cfg(test)]
                let ordinal = update.ordinal;
                waits.observe(&update.event);
                let _ = events.send(update);
                #[cfg(test)]
                if let Some(hold) = &hold {
                    hold.pass(ordinal);
                }
            };
            let mut result = match (python, &reach) {
                (Some((consent, python)), _) => {
                    let ran = runtime_v1::run_python(
                        request,
                        host,
                        reach.python_mode(),
                        consent,
                        &*python,
                        &deliver,
                    );
                    Completed {
                        record: None,
                        report: ran.report,
                        part: ran.part.map(|part| Part {
                            reached: part.reached,
                            rounds: part.rounds,
                        }),
                        python_failure: ran.failure,
                    }
                }
                (None, Reach::UpTo(step)) => {
                    let ran = runtime_v1::run_up_to(request, host, step, &deliver);
                    let (reached, rounds) = (ran.reached, ran.rounds);
                    Completed {
                        record: None,
                        report: ran.report,
                        part: Some(Part { reached, rounds }),
                        python_failure: None,
                    }
                }
                (None, Reach::All | Reach::StepByStep) => Completed {
                    record: None,
                    report: runtime_v1::run_with_waits(request, host, &deliver),
                    part: None,
                    python_failure: None,
                },
            };
            if let Some(record) = &mut record {
                record.reported(
                    &result.report,
                    result.python_failure == Some(runtime_v1::PythonFailure::Uncertain),
                );
            }
            result.record = record;
            let _ = terminal.try_send(result);
            #[cfg(test)]
            terminal_sent.store(true, std::sync::atomic::Ordering::Release);
        };
        if threaded {
            // Without a thread the run is lost, and the screen says so.
            let _ = std::thread::Builder::new().spawn(worker);
        } else {
            executor.spawn(async move { worker() }).detach();
        }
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
                let observation_limit = usize::MAX;
                // Looked up before the events are taken. The worker sends all events
                // of a step before it stops, so those of this stop are among them.
                let stop = gate.as_ref().map_or(0, stepping::Gate::number);
                let updates: Vec<_> = observations.try_iter().take(observation_limit).collect();
                let continuing = this.update_in(cx, |s, w, c| {
                    s.apply_in_memory_observation(
                        &receipt,
                        next,
                        (updates, stop),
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

    fn capture_run_wire(
        &mut self,
        mut panel: Panel,
        has_python: bool,
        needs_store: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let draft = self.document.editable().expect("matching pin");
        let snapshot = draft.workflow_draft().wire_snapshot();
        let ticket = Rc::new(());
        let store = if needs_store { self.web_store() } else { None };
        panel.loading_connections = store.is_some();
        panel.pending_consent = Some(ticket.clone());
        self.in_memory = Some(panel);
        c.notify();
        let work = c.background_spawn(async move {
            let bytes = snapshot.to_bytes().ok()?;
            let hash = Sha256::digest(&bytes).into();
            Some(Box::new(RunWire {
                catalog: store.and_then(|s| s.list().ok()).unwrap_or_default(),
                snapshot,
                bytes: Arc::new(bytes),
                hash,
            }))
        });
        c.spawn_in(w, async move |this, cx| {
            let captured = work.await;
            let _ = this.update_in(cx, |s, w, c| {
                let Some(panel) = s.in_memory.as_mut() else {
                    return;
                };
                if !panel.holds_consent(&ticket) {
                    return;
                }
                panel.pending_consent = None;
                panel.loading_connections = false;
                if captured.is_none() || !s.in_memory.as_ref().is_some_and(|p| p.current(s)) {
                    s.close_in_memory(w, c);
                    s.set_notice(consent_changed(has_python), true);
                    return;
                }
                s.in_memory.as_mut().expect("held panel").run_wire = captured;
                s.start_in_memory(w, c);
            });
        })
        .detach();
    }

    fn reject_run_setup(
        &mut self,
        panel: Panel,
        reason: Msg,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.in_memory = Some(panel);
        self.close_in_memory(w, c);
        self.set_notice(reason, true);
    }

    // Check again before dispatch. The runtime also checks the binding on
    // every secret read, including the gap between dispatch and a later GET.
    fn check_confirmed_connections(
        &mut self,
        consent: Consent,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(web) = consent
            .web
            .as_ref()
            .filter(|web| !web.connections.is_empty())
        else {
            return self.start_confirmed_in_memory(Some(consent), w, c);
        };
        let expected = web.connections.clone();
        let store = self.web_store();
        let ticket = Rc::new(());
        let panel = self.in_memory.as_mut().expect("held consent");
        panel.pending_consent = Some(ticket.clone());
        panel.loading_connections = true;
        w.focus(&panel.back, c);
        c.notify();
        let work = c.background_spawn(async move {
            store.and_then(|s| s.list().ok()).is_some_and(|list| {
                expected
                    .iter()
                    .all(|connection| list.iter().any(|saved| saved.connection() == connection))
            })
        });
        c.spawn_in(w, async move |this, cx| {
            let matches = work.await;
            let _ = this.update_in(cx, |s, w, c| {
                let Some(panel) = s.in_memory.as_mut().filter(|p| p.holds_consent(&ticket)) else {
                    return;
                };
                panel.pending_consent = None;
                panel.loading_connections = false;
                if !w.is_window_active() {
                    s.close_in_memory(w, c);
                } else if !s.in_memory.as_ref().is_some_and(|p| p.current(s)) {
                    s.close_in_memory(w, c);
                    s.set_notice(consent_changed(consent.python.is_some()), true);
                } else if !matches {
                    s.close_in_memory(w, c);
                    let problem =
                        runtime_v1::WebProblem::Refused(runtime_v1::WebRefusal::ConnectionChanged);
                    s.set_status(web_run::problem(problem, s.locale), true);
                } else {
                    s.start_confirmed_in_memory(Some(consent), w, c);
                }
            });
        })
        .detach();
    }

    fn ask_run_consent(
        &mut self,
        mut panel: Panel,
        key: RunKey,
        has_python: bool,
        (web_needs, once): (Vec<runtime_v1::WebNeed>, Vec<Id>),
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let web = if web_needs.is_empty() {
            None
        } else if !self.web_available() {
            self.reject_run_setup(panel, web_run::WINDOWS_ONLY, w, c);
            return;
        } else {
            let catalog = &panel
                .run_wire
                .as_ref()
                .expect("captured before consent")
                .catalog;
            match web_run::WebRun::prepare(self, key.clone(), web_needs, &once, catalog) {
                Ok(web) => Some(web),
                Err(problem) => {
                    self.in_memory = Some(panel);
                    self.close_in_memory(w, c);
                    self.set_status(web_run::problem(problem, self.locale), true);
                    return;
                }
            }
        };
        let (web, detail) = match web {
            Some((web, detail)) => (Some(web), detail),
            None => (None, String::new()),
        };
        let mode = panel.reach.python_mode();
        let review = if has_python {
            let draft = self.document.editable().expect("matching draft pin");
            match python_run::Review::new(self, draft, key, mode.clone()) {
                Ok(review) if web.is_some() => Some(review.with_web(&detail)),
                Ok(review) => Some(review),
                Err(reason) => return self.reject_run_setup(panel, reason, w, c),
            }
        } else {
            None
        };
        let ticket = Rc::new(());
        let held = ticket.clone();
        panel.pending_consent = Some(held.clone());
        self.in_memory = Some(panel);
        c.notify();
        let finish = move |s: &mut Self, answer, w: &mut Window, c: &mut Context<Self>| {
            let Some(panel) = s.in_memory.as_mut().filter(|p| p.holds_consent(&ticket)) else {
                return;
            };
            panel.pending_consent = None;
            match answer {
                Ok(Some(consent)) if w.is_window_active() => {
                    if s.in_memory.as_ref().is_some_and(|panel| panel.current(s)) {
                        s.check_confirmed_connections(consent, w, c);
                    } else {
                        s.close_in_memory(w, c);
                        s.set_notice(consent_changed(has_python), true);
                    }
                }
                Err(reason) => {
                    s.close_in_memory(w, c);
                    s.set_notice(reason, true);
                }
                _ => s.close_in_memory(w, c),
            }
        };
        if let Some(review) = review {
            review.ask(
                self,
                w,
                c,
                move |s, w, _| {
                    w.is_window_active()
                        && s.in_memory.as_ref().is_some_and(|panel| {
                            panel.current(s)
                                && panel.reach.python_mode() == mode
                                && panel.holds_consent(&held)
                        })
                },
                move |s, answer, w, c| {
                    let consent = answer.map(|run| {
                        run.map(|python| Consent {
                            python: Some(python),
                            web,
                        })
                    });
                    finish(s, consent, w, c);
                },
            );
        } else {
            let title = self.locale.label(Msg::Source(
                "Allow web requests?",
                "Cho phép gửi yêu cầu web?",
            ));
            let answer = crate::ui::dialog::confirm_run(self.locale, title, &detail, w, c);
            c.spawn_in(w, async move |this, cx| {
                let consent = answer.await.then_some(Consent { python: None, web });
                let _ = this.update_in(cx, |s, w, c| finish(s, Ok(consent), w, c));
            })
            .detach();
        }
    }

    fn apply_in_memory_observation(
        &mut self,
        receipt: &in_memory_run_visit::Receipt,
        generation: NonZeroU64,
        // And the last stop of which every event is in here or was before.
        (updates, stop): (Vec<StepUpdate>, usize),
        terminal: (Option<Completed>, bool),
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        let Some(mut panel) = self.in_memory.take() else {
            return false;
        };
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
                    .last_card_event
                    .is_some_and(|last| update.ordinal <= last)
            {
                continue;
            }
            // Inner events belong to the call's elapsed time. Only a missing
            // ordinal breaks continuity, even when the missing event was inside.
            if active
                .last_card_event
                .replace(update.ordinal)
                .is_some_and(|last| last.checked_add(1) != Some(update.ordinal))
            {
                active.card_starts.clear();
            }
            if self
                .document
                .editable()
                .is_some_and(|draft| draft.node(&update.event.node).is_none())
            {
                continue;
            }
            let at = c.background_executor().now().duration_since(active.started);
            let id = &update.event.node;
            match update.event.phase {
                Phase::Started => {
                    active.card_times.remove(id);
                    active.card_starts.insert(id.clone(), at);
                }
                Phase::Completed => {
                    active.card_times.remove(id);
                    if let Some(start) = active.card_starts.remove(id) {
                        active
                            .card_times
                            .insert(id.clone(), at.saturating_sub(start));
                    }
                }
                _ => {}
            }
            active.progress.observe(update);
            changed = true;
        }
        let waiting = active.pause.left();
        if active.waiting != waiting {
            active.waiting = waiting;
            changed = true;
        }
        let took = c.background_executor().now();
        let took = took.duration_since(active.started);
        changed |= active.progress.tick(took, active.requested_stop);
        changed |= self.step_arrived(active, stop, w, c);
        if let Some(Completed {
            record,
            report: mut finished,
            part,
            python_failure,
        }) = completed
            && finished.workflow_id == active.workflow
            && finished.revision == active.revision
            && finished.generation == generation.get()
            && active.visit.finish(self, receipt, generation)
        {
            // Keep the exact Stop ID before inner events give way to their call.
            let stop_id = finished
                .events
                .last()
                .filter(|event| {
                    finished.terminal == runtime_v1::Terminal::WorkflowStopped
                        && event.phase == Phase::Completed
                })
                .map(|event| event.node.clone());
            let python = active
                .python
                .then(|| python_run::outcome(self.document.editable(), &finished, python_failure))
                .flatten();
            if let Some(reason) =
                python_failure.filter(|reason| *reason != runtime_v1::PythonFailure::Uncertain)
                && let Some(node) = finished
                    .rejected_node
                    .as_ref()
                    .or_else(|| finished.events.last().map(|event| &event.node))
            {
                let text = self.locale.label(python_choice::selection_problem(reason));
                finished.log.record(node, None, text);
            }
            let inside = { self.document.editable() }
                .and_then(|draft| subflow_steps::ended_inside(draft, &finished));
            let finished = match self.document.editable() {
                Some(draft) => subflow_steps::seen(draft, finished),
                None => finished,
            };
            // A completed Python worker can report success before Stop reaches the UI.
            // Use its authoritative outcome for both the list and Results.
            let stopped = active.requested_stop && !active.python && !active.web;
            if active.requested_stop && finished.terminal != runtime_v1::Terminal::Succeeded {
                active.sent_inputs.clear();
            }
            let unsaved = record.as_ref().is_some_and(|record| record.unsaved);
            if let Some(record) = record {
                active.entry.accept(record);
            }
            active.entry.finish(
                self.document.editable(),
                &finished,
                stop_id,
                stopped,
                python.is_some_and(python_run::Outcome::uncertain),
                self.locale,
            );
            // A failed final step has no Completed event. Only time a start
            // observed during this run, up to receipt of its terminal report.
            if matches!(finished.terminal, runtime_v1::Terminal::Failed(_))
                && let Some(last) = finished.events.last()
                && let Some(start) = active.card_starts.remove(&last.node)
            {
                active
                    .card_times
                    .insert(last.node.clone(), took.saturating_sub(start));
            }
            let ended = results::Ended {
                identity: active.identity,
                started: active.entry.started(),
                utc_offset_seconds: active.entry.utc_offset_seconds(),
                export_names: active.entry.take_export_names(),
                report: finished,
                inside,
                python,
                unsaved,
                stopped,
                sent_inputs: std::mem::take(&mut active.sent_inputs),
                files: std::mem::take(&mut active.files),
                took,
                until: part.and_then(|part| self.part_ran(&panel.reach, part)),
                pin: panel.pin,
            };
            // The visit is over. What it gave no longer holds the workbench.
            let identity = active.identity;
            let times = std::mem::take(&mut active.card_times);
            self.show_ended_run(ended, (!panel.in_results).then_some(panel.origin), w, c);
            self.publish_card_times(identity, times);
            return false;
        }
        if disconnected {
            active.disconnected = true;
            active.entry.lost();
            if active.python {
                self.set_notice(python_run::UNCERTAIN, true);
            } else if active.web {
                self.set_notice(web_run::UNCERTAIN, true);
            }
            active.sent_inputs.clear();
            active.progress.shown = true;
            w.focus(&panel.back, c);
            changed = true;
        }
        let keep_polling = !active.disconnected;
        self.in_memory = Some(panel);
        if changed {
            c.notify();
        }
        keep_polling
    }

    /// What Results say of a run that was not for the whole workflow.
    fn part_ran(&self, reach: &Reach, part: Part) -> Option<results::Until> {
        let Reach::UpTo(step) = reach else {
            return None;
        };
        let draft = self.document.editable()?;
        let title = draft.localized_title(draft.node(step)?, self.locale);
        Some(results::Until {
            step: step.clone(),
            title: title.to_owned(),
            reached: part.reached,
            rounds: { part.rounds.iter() }.map(|(_, rounds)| *rounds).collect(),
        })
    }

    /// The second of two quick presses on Run lands on Stop, which has taken its
    /// place. It was meant for Run.
    fn run_just_began(&self, c: &App) -> bool {
        let active = self.in_memory.as_ref().and_then(|p| p.active.as_ref());
        active.is_some_and(|active| second_press(active.started, c))
    }

    fn stop_in_memory(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.unasked = None;
        let Some(mut panel) = self.in_memory.take() else {
            return;
        };
        if let Some(active) = panel.active.as_mut()
            && active
                .visit
                .request_stop(self, &active.receipt, active.identity.run)
        {
            active.requested_stop = true;
            active.stopped_at = Some(c.background_executor().now());
            if !active.python {
                active.sent_inputs.clear();
            }
            // The way out shows from now on.
            active.progress.shown = true;
            w.focus(&panel.back, c);
            c.notify();
        }
        self.in_memory = Some(panel);
    }

    pub(super) fn in_memory_view(
        &self,
        panel: &Panel,
        window: &Window,
        c: &Context<Self>,
    ) -> AnyElement {
        if let Some(active) = &panel.active {
            return self.running_view(panel, active, window, c);
        }
        self.questions_view(panel, window, c)
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;

    mod web_tests {
        include!("web_run_test.rs");
    }
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{
        Bindings, Command, EditorSession, Input, InsertionSlot, Variable, WorkflowDocument,
        workflow::WorkflowDraft,
    };

    include!("in_memory_run_reader_test.rs");
    include!("in_memory_run_refusal_test.rs");
    include!("in_memory_run_typed_test.rs");
    include!("loop_run_test.rs");
    include!("try_run_test.rs");
    include!("review2_run_test.rs");
    include!("review3_run_test.rs");
    include!("review7_run_test.rs");
    include!("review_l1_run_test.rs");
    include!("log_and_wait_run_test.rs");
    include!("result_export_mounted_test.rs");
    include!("review10_export_mounted_test.rs");
    include!("in_memory_run_observer_test.rs");
    include!("run_files_test.rs");

    /// Run setup without starting, which the user's Run skips when the
    /// workflow asks for nothing. Tests set the hooks of a run in it.
    fn open_run_setup(studio: &Entity<Studio>, test: &mut VisualTestContext) {
        studio.update_in(test, |s, w, c| s.open_in_memory(None, w, c));
        questions::read_first(test);
    }

    /// Until the report of the run is on screen.
    fn finish_run(test: &mut VisualTestContext) {
        for _ in 0..40 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            if test.debug_bounds("run-results-status").is_some() {
                return;
            }
        }
        panic!("the run did not finish");
    }

    #[gpui::test]
    fn a_step_of_the_run_comes_into_sight_and_nothing_else_changes(app: &mut TestAppContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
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
            limit.set(0);
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            draw(test);
            studio.update_in(test, |s, w, _| {
                s.scroll.set_offset(Point::default());
                w.refresh();
            });
            draw(test);
            let start = studio.read_with(test, |s, _| s.scroll.offset());
            // A run that ends at once would only blink.
            assert!(test.debug_bounds("run-progress").is_none());
            limit.set(16);
            for _ in 0..16 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
            }
            let latest = studio.read_with(test, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                let latest = active.progress.latest().unwrap();
                (latest.event.node.clone(), latest.ordinal)
            });
            assert_eq!(latest, (id("trim_7"), 15), "every event of the run came");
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
            studio.read_with(test, |s, _| {
                let (node, aperture) = target(s);
                assert!(
                    node.bottom() > aperture.bottom(),
                    "the last step is out of sight"
                );
                assert_eq!(s.scroll.offset(), start, "the flowchart does not follow");
            });
            // The marks are on the cards. The line below has the way there.
            let list = test.debug_bounds("run-progress-toggle").unwrap();
            test.simulate_click(list.center(), Default::default());
            draw(test);
            if locale == Locale::En {
                let row = test.debug_bounds("run-progress-step-trim_7").unwrap();
                test.simulate_click(row.center(), Default::default());
            } else {
                // The button has the keyboard, and the list is one Tab further.
                test.simulate_keystrokes("tab enter");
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
                s.progress_key_for_test("enter", w, c);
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
                studio.update_in(test, |s, w, c| s.progress_key_for_test("enter", w, c));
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
                if test.debug_bounds("run-results-status").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("run-progress").is_none());
            studio.read_with(test, |s, c| {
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
            crate::ui::init_studio_kit(c);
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
                if test.debug_bounds("run-results-status").is_some() {
                    break;
                }
            }
            // A failed run opens on its reason, the others on a result.
            assert_eq!(
                test.debug_bounds("run-results-show-step").is_some(),
                fail && !studio.read_with(test, |s, _| s.shows_step_form())
            );
            assert_eq!(test.debug_bounds("result-value").is_some(), !fail);
            studio.read_with(test, |s, _| {
                let report = s.last_report().unwrap();
                let summary = s.results_summary().unwrap();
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
            // A card that the run did not come to is pale and has no mark; a row
            // of Steps has the mark.
            let flowchart = studio.read_with(test, |s, _| {
                s.document.editable().unwrap().view == View::Flowchart
            });
            for (terminal, live, marked) in [
                ("r4-run-terminal-mark-first", "r4-run-node-mark-first", true),
                ("r4-run-terminal-mark-last", "r4-run-node-mark-last", true),
                (
                    "r4-run-terminal-mark-never",
                    "r4-run-node-mark-never",
                    !flowchart,
                ),
            ] {
                assert_eq!(test.debug_bounds(terminal).is_some(), marked, "{terminal}");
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
            // The words still say what the pale card shows.
            assert!(test.debug_bounds("r4-run-terminal-mark-never").is_none());
            let tree = test.update(|w, _| w.debug_a11y_tree_json().unwrap());
            assert!(tree.contains(Mark::NotTaken.label(locale)), "{tree}");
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
                // The reason leads to its step, in view and selected.
                if let Some(show_step) = test.debug_bounds("run-results-show-step") {
                    assert!(show_step.size.height >= px(24.));
                    test.simulate_click(show_step.center(), Modifiers::default());
                } else {
                    assert!(studio.read_with(test, |s, _| s.shows_step_form()));
                }
                for _ in 0..3 {
                    draw(test);
                    test.update(|w, c| w.simulate_next_frame(c));
                }
                draw(test);
                studio.read_with(test, |s, _| {
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.selected, Some(id("last")));
                    assert_eq!(draft.workflow_bytes(), before.0);
                    let card = s.canvas_controls.borrow()["node-last"].bounds.get();
                    assert!(card.intersects(&s.scroll.bounds()));
                });
            }
            let dock = test.debug_bounds("results-dock").unwrap();
            assert!(test.debug_bounds("designer-scroll").unwrap().bottom() <= dock.top());
            // The failed step may already be open in the panel.
            if studio.read_with(test, |s, _| s.picker.is_some()) {
                test.simulate_keystrokes("escape");
                draw(test);
            }
            if !studio.read_with(test, |s, _| s.sheet.results) {
                studio.update_in(test, |s, w, c| s.toggle_results(w, c));
                draw(test);
            }
            if let Some(activity) = test.debug_bounds("result-page-1") {
                test.simulate_click(activity.center(), Modifiers::default());
            } else {
                results::tests::choose_entry(test, "results-tab-steps");
            }
            draw(test);
            for step in ["first", "last", "never", "after"] {
                let row = format!("run-summary-step-{step}").leak();
                let row = test.debug_bounds(row).unwrap();
                assert!(row.size.height >= px(24.), "{step}");
            }
            // Escape goes back. The marks stay while the workflow is the same.
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("results-sheet").is_none());
            assert!(test.debug_bounds("results-sheet").is_none());
            assert!(test.debug_bounds("r4-run-terminal-mark-first").is_some());
            studio.update_in(test, |s, w, c| {
                s.document.editable_mut().unwrap().selected = Some(id("after"));
                s.execute(palette::Command::Duplicate, w, c);
            });
            draw(test);
            assert!(test.debug_bounds("r4-run-terminal-mark-first").is_none());
            assert!(studio.read_with(test, |s, _| s.run_terminal_mark(&id("last")).is_none()));
        }
    }

    #[gpui::test]
    fn studio_runtime_v1_runs_real_editor_authored_trim_then_replace_without_mutation(
        app: &mut TestAppContext,
    ) {
        run_journey(app, false, false, false, false, false);
    }

    #[gpui::test]
    fn r4_terminal_dock_toolbar_and_stop_use_one_current_run_visit(app: &mut TestAppContext) {
        run_journey(app, true, false, false, false, false);
    }

    #[gpui::test]
    fn r4_actual_latest_observation_marks_exact_designer_node(app: &mut TestAppContext) {
        run_journey(app, true, true, false, false, false);
    }

    #[gpui::test]
    fn r4_toolbar_stop_same_visit_pointer_and_keyboard(app: &mut TestAppContext) {
        run_journey(app, true, false, true, false, false);
    }
    #[gpui::test]
    fn the_questions_of_a_run_stay_inside_every_window(app: &mut TestAppContext) {
        run_journey(app, true, false, false, true, false);
    }
    #[gpui::test]
    fn the_workbench_is_free_after_a_run_and_the_results_stay(app: &mut TestAppContext) {
        run_journey(app, false, false, false, false, true);
    }

    fn run_journey(
        app: &mut TestAppContext,
        shortcut: bool,
        marks: bool,
        toolbar_stop: bool,
        chip: bool,
        editing: bool,
    ) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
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
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) =
                app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(if locale == Locale::En {
                size(px(1440.), px(900.))
            } else {
                size(px(1024.), px(768.))
            });
            test.simulate_accessibility_activation();
            let normalized_name = "Order label formatted for the regional dispatch report";
            let trimmed_name = "Order label received from the international shipping team";
            let output = |key, name: &str| Variable {
                id: id(key),
                name: name.into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            };
            let doc = WorkflowDocument::with_variables(
                id("order_labels"),
                7,
                vec![],
                vec![
                    output("normalized_label", normalized_name),
                    output("trimmed_label", trimmed_name),
                ],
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
                assert!(test.debug_bounds("runtime-v1-dialog").is_some());
                test.simulate_keystrokes("shift-f5");
                draw(test);
                let hold = studio.read_with(test, |s, _| {
                    let panel = s.in_memory.as_ref().unwrap();
                    assert_eq!(panel.execution_status(s), Some(ExecutionStatus::Setup));
                    assert!(panel.active.is_none());
                    panel.hold_terminal_delivery.clone()
                });
                assert!(test.debug_bounds("runtime-v1-dialog").is_some());
                assert!(test.debug_bounds("runtime-v1-run").is_some());
                if chip {
                    // The dialog and its Run stay inside every window.
                    let before = test.update(|w, _| w.viewport_size());
                    for (width, height) in [(352., 260.), (640., 430.), (1440., 900.)] {
                        test.simulate_resize(size(px(width), px(height)));
                        draw(test);
                        let dialog = test.debug_bounds("runtime-v1-dialog").unwrap();
                        questions::read_first(test);
                        let submit = test.debug_bounds("runtime-v1-submit").unwrap();
                        let bar = test.debug_bounds("studio-document-titlebar").unwrap();
                        let at = format!("{width}x{height}");
                        assert!(dialog.top() >= bar.bottom(), "{at}");
                        assert!(dialog.bottom() <= px(height), "{at}");
                        assert!(dialog.left() >= px(0.) && dialog.right() <= px(width));
                        assert!(dialog.contains(&submit.center()), "{at}");
                    }
                    test.simulate_resize(before);
                    draw(test);
                }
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
                questions::read_first(test);
                let submit = test.debug_bounds("runtime-v1-submit").unwrap();
                test.simulate_click(submit.center(), Modifiers::default());
                if marks {
                    for _ in 0..12 {
                        draw(test);
                        if studio.read_with(test, |s, _| {
                            s.running_mark(&id("trim_order")) == Some(RunningMark::Now)
                        }) {
                            break;
                        }
                        test.executor().advance_clock(Duration::from_millis(20));
                    }
                    studio.read_with(test, |s, _| {
                        assert_eq!(s.running_mark(&id("trim_order")), Some(RunningMark::Now));
                        assert!(s.running_mark(&id("replace_order")).is_none());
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
                            .progress
                            .latest()
                            .is_some_and(|u| {
                                u.event.node == id("replace_order")
                                    && u.event.phase == Phase::Completed
                            })
                    }) {
                        break;
                    }
                }
                test.executor().advance_clock(Duration::from_millis(300));
                draw(test);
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
                            s.running_mark(&id("replace_order")),
                            Some(RunningMark::Done)
                        );
                        assert_eq!(
                            s.running_mark(&id("trim_order")),
                            Some(RunningMark::Done),
                            "a step that is done keeps its mark"
                        );
                    });
                    assert!(
                        test.debug_bounds("r4-run-node-mark-replace_order")
                            .is_some()
                    );
                    assert!(test.debug_bounds("r4-run-node-mark-trim_order").is_some());
                    test.update(|w, _| {
                        assert!(
                            w.debug_a11y_tree_json()
                                .unwrap()
                                .contains(RunningMark::Done.label(locale))
                        )
                    });
                }
                if chip {
                    // One line below the flowchart, and the list of the steps
                    // when it is asked for. Stop stays on the bar.
                    let toggle = |test: &mut VisualTestContext| {
                        let at = test.debug_bounds("run-progress-toggle").unwrap();
                        test.simulate_click(at.center(), Default::default());
                        draw(test);
                    };
                    let sizes = [
                        (1440., 900.),
                        (800., 600.),
                        (640., 430.),
                        (640., 400.),
                        (352., 260.),
                    ];
                    for ((width, height), list) in sizes
                        .into_iter()
                        .flat_map(|size| [(size, false), (size, true)])
                    {
                        test.simulate_resize(size(px(width), px(height)));
                        test.executor().advance_clock(Duration::from_millis(300));
                        draw(test);
                        if list {
                            toggle(test);
                        }
                        let at = format!("{width}x{height}");
                        let view = test.debug_bounds("run-progress").expect("the run");
                        let bar = test.debug_bounds("studio-document-titlebar").unwrap();
                        let stop = test.debug_bounds("runtime-v1-toolbar-stop").expect("Stop");
                        assert!(bar.contains(&stop.center()) && stop.right() <= px(width));
                        assert!(view.top() >= bar.bottom(), "{at}");
                        assert!(view.bottom() <= px(height) && view.right() <= px(width));
                        assert!(view.left() >= px(0.), "{at}");
                        let steps = test.debug_bounds("run-progress-steps");
                        assert_eq!(steps.is_some(), list, "{at}");
                        // One visible elapsed time, wherever this width puts it.
                        let clock = test.debug_bounds("toolbar-run-time");
                        let local = test.debug_bounds("run-progress-time");
                        match (clock, local) {
                            (Some(time), None) => {
                                assert!(
                                    bar.contains(&time.center()) && time.right() <= stop.left(),
                                    "{at}"
                                );
                            }
                            (None, Some(time)) => assert!(view.contains(&time.center()), "{at}"),
                            _ => panic!("expected exactly one elapsed time at {at}"),
                        }
                        assert!(test.debug_bounds("runtime-v1-dialog").is_none());
                        if list {
                            let row = test.debug_bounds("run-progress-step-trim_order");
                            assert!(view.contains(&row.unwrap().center()), "{at}");
                            toggle(test);
                        } else {
                            let line = px(crate::workbench::m::RESULTS_BAR as f32);
                            assert_eq!(view.size.height, line, "{at}");
                        }
                    }
                    test.simulate_resize(size(px(1024.), px(768.)));
                    draw(test);
                }
                let old_stop = studio.read_with(test, |s, _| {
                    let p = s.in_memory.as_ref().unwrap();
                    p.active.as_ref().unwrap().identity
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
                        // Run was here, so the keyboard is on Stop already.
                        test.update(|w, c| {
                            assert!(studio.read(c).runtime_run_trigger.is_focused(w))
                        });
                        // Later than a second press that was meant for Run.
                        test.executor().advance_clock(SECOND_PRESS);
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
                        s.invoke_toolbar_stop(old_stop, w, c);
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
                finish_run(test);
                studio.read_with(test, |s, _| {
                    assert!(s.in_memory.is_none());
                    // It ended before Stop was heard, so nothing of it is shown.
                    assert!(s.last_report().unwrap().outputs.is_empty());
                });
                assert!(test.debug_bounds("runtime-v1-run").is_some());
                if marks {
                    assert!(
                        test.debug_bounds("r4-run-node-mark-replace_order")
                            .is_none()
                    );
                    assert!(studio.read_with(test, |s, _| {
                        s.running_mark(&id("replace_order")).is_none()
                    }));
                }
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_none()
                );
                test.update(|w, _| {
                    let ax = w.debug_a11y_tree_json().unwrap();
                    assert!(ax.contains(ExecutionStatus::Stopped.label(locale)));
                });
                assert_eq!(studio.read_with(test, snapshot), before);
                test.simulate_keystrokes("shift-f5 escape");
                draw(test);
                assert!(test.debug_bounds("results-sheet").is_none());
                assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
                open_run_setup(&studio, test);
                draw(test);
                if toolbar_stop {
                    studio.update_in(test, |s, w, c| {
                        s.invoke_toolbar_stop(old_stop, w, c);
                        assert!(s.in_memory.as_ref().unwrap().active.is_none());
                    });
                }
            }
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            finish_run(test);
            for output in ["trimmed_label", "normalized_label"] {
                let row = format!("run-results-output-{output}").leak();
                let row = test.debug_bounds(row).unwrap().center();
                test.simulate_click(row, Modifiers::default());
                draw(test);
                let text = if output == "trimmed_label" {
                    "Đơn/2026/08"
                } else {
                    "Đơn-2026-08"
                };
                assert!(
                    test.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
                );
            }
            test.update(|w, c| {
                let ax = w.debug_a11y_tree_json().unwrap();
                let s = studio.read(c);
                let report = s.last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert!(ax.contains(ExecutionStatus::Succeeded.label(locale)));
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
            // Results lie below the flowchart and the bar offers Run again.
            let sheet = test.debug_bounds("results-sheet").expect("the sheet");
            let bar = test.debug_bounds("studio-document-titlebar").unwrap();
            let canvas = studio.read_with(test, |s, _| s.scroll.bounds());
            assert!(bar.bottom() <= canvas.top() && canvas.bottom() <= sheet.top());
            assert!(canvas.size.height > px(0.));
            assert!(test.debug_bounds("runtime-v1-dialog").is_none());
            assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_none());
            assert!(test.debug_bounds("runtime-v1-run").is_some());
            if editing {
                // The workbench is free: one Undo is one Undo, and the results
                // stay and say that they are from before it.
                assert!(test.debug_bounds("toggle-properties").is_some());
                assert!(test.debug_bounds("toggle-actions").is_some());
                assert!(test.debug_bounds("run-results-old").is_none());
                test.simulate_keystrokes("ctrl-z");
                draw(test);
                studio.read_with(test, |s, _| {
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.document().body().len(), 1);
                    assert_ne!(d.workflow_bytes(), before.0);
                    assert!(s.last_report().is_some());
                });
                assert!(test.debug_bounds("results-sheet").is_some());
                assert!(test.debug_bounds("run-results-old").is_some());
                open_run_setup(&studio, test);
                draw(test);
                // They keep their place until the next run has its own.
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_some()
                );
                test.simulate_keystrokes("escape");
                draw(test);
                continue;
            }
            // The report stays beside the canvas at every size.
            for (width, height) in [(1280., 720.), (640., 430.), (352., 320.)] {
                test.simulate_resize(size(px(width), px(height)));
                draw(test);
                let low = height < 640.;
                assert!(test.debug_bounds("results-sheet").is_some());
                if low {
                    test.simulate_keystrokes("escape");
                    draw(test);
                    assert!(test.debug_bounds("results-sheet").is_none());
                    test.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
                    let tab = test.debug_bounds("results-toggle").unwrap();
                    assert!(tab.right() <= px(width));
                    test.simulate_click(tab.center(), Modifiers::default());
                    draw(test);
                    let page = test.debug_bounds("results-sheet").expect("the view");
                    assert!(page.right() <= px(width) && page.bottom() <= px(height));
                }
                let canvas = test.debug_bounds("designer-scroll").unwrap();
                let dock = test.debug_bounds("results-dock").unwrap();
                assert!(canvas.size.height > px(0.) && canvas.bottom() <= dock.top());
                let viewer = test.debug_bounds("result-viewer").unwrap();
                assert!(
                    viewer.right() <= px(width) && viewer.bottom() <= px(height),
                    "{width}x{height}: dock {dock:?}, result viewer {viewer:?}"
                );
                assert!(viewer.size.height > px(0.) && viewer.size.width > px(0.));
                let reading = test.debug_bounds("result-reading").unwrap();
                let value = test.debug_bounds("result-value").unwrap();
                let visible = value
                    .intersect(&reading)
                    .intersect(&viewer)
                    .intersect(&dock);
                assert!(
                    visible.top() == value.top()
                        && visible.size.height >= px(18.)
                        && visible.size.width == value.size.width
                        && visible.size.width > px(0.),
                    "{locale:?} {width}x{height}: expected a full result line, got {visible:?} of {value:?}; \
                     reading {reading:?}, viewer {viewer:?}, dock {dock:?}"
                );
                if width == 352. {
                    let status = test.debug_bounds("run-results-status").unwrap();
                    let menu = test.debug_bounds("results-view-menu").unwrap();
                    assert!(status.right() <= menu.left() && menu.right() <= dock.right());
                    let normalized = "run-results-output-normalized_label";
                    let trimmed = "run-results-output-trimmed_label";
                    let (next, back) = if test.debug_bounds(trimmed).unwrap().top()
                        < test.debug_bounds(normalized).unwrap().top()
                    {
                        ("up", "down")
                    } else {
                        ("down", "up")
                    };
                    for (key, selector, name, text) in [
                        (next, trimmed, trimmed_name, "Đơn/2026/08"),
                        (back, normalized, normalized_name, "Đơn-2026-08"),
                    ] {
                        test.simulate_keystrokes(key);
                        draw(test);
                        let list = test.debug_bounds("results-list").unwrap();
                        let row = test.debug_bounds(selector).unwrap();
                        assert_eq!(list.intersect(&row), row, "{locale:?}: {selector}");
                        test.update(|w, _| {
                            let ax = w.debug_a11y_tree_json().unwrap();
                            assert!(ax.contains(text));
                            let tree: serde_json::Value = serde_json::from_str(&ax).unwrap();
                            let focused = tree["gpui_focus"].as_str().unwrap();
                            let label = &tree["nodes"][focused]["aria"];
                            assert_eq!(label["role"], "ListItem");
                            let caption = label["label"]
                                .as_str()
                                .and_then(|label| label.strip_prefix(name));
                            assert!(caption.is_some_and(|caption| caption.starts_with(", ")));
                        });
                    }
                }
                assert!(test.update(|w, _| {
                    crate::ui::spoken(w.debug_a11y_tree_json()).contains("Đơn-2026-08")
                }));
                assert!(
                    test.debug_bounds("run-results-output-normalized_label")
                        .is_some()
                );
                assert_eq!(studio.read_with(test, snapshot), before);
            }
            test.simulate_resize(size(px(1280.), px(720.)));
            draw(test);
            // The steps of the run, and the same step in the workflow.
            if !studio.read_with(test, |s, _| s.sheet.results) {
                studio.update_in(test, |s, w, c| s.toggle_results(w, c));
                draw(test);
            }
            if let Some(activity) = test.debug_bounds("result-page-1") {
                test.simulate_click(activity.center(), Modifiers::default());
            } else {
                results::tests::choose_entry(test, "results-tab-steps");
            }
            draw(test);
            let step = test.debug_bounds("run-summary-step-replace_order").unwrap();
            test.simulate_click(step.center(), Modifiers::default());
            draw(test);
            let show = test.debug_bounds("run-step-show").unwrap();
            test.simulate_click(show.center(), Modifiers::default());
            draw(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected, Some(id("replace_order")));
                assert_eq!(d.workflow_bytes(), before.0);
            });
            let canvas = test.debug_bounds("designer-scroll").unwrap();
            let dock = test.debug_bounds("results-dock").unwrap();
            assert!(canvas.bottom() <= dock.top());
            studio.update(test, |s, _| {
                s.document.editable_mut().unwrap().selected = Some(id("trim_order"));
            });
            // Revealing a step keeps its log in the dock.
            // Return to Output before checking that a rerun keeps it visible.
            assert!(
                test.debug_bounds("run-summary-step-replace_order")
                    .is_some()
            );
            results::tests::choose_entry(test, "results-tab-results");
            draw(test);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            open_run_setup(&studio, test);
            draw(test);
            // The run that was stopped above is the first.
            let last = if shortcut { 2 } else { 1 };
            assert_eq!(studio.read_with(test, |s, _| s.in_memory_generation), last);
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_some()
            );
            studio.update_in(test, |s, w, c| {
                s.invoke_in_memory_run(&old_launch, w, c);
                s.invoke_in_memory_back(&old_back, w, c);
                assert!(s.in_memory.as_ref().is_some_and(|p| p.active.is_none()));
            });
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap().center();
            test.simulate_click(submit, Modifiers::default());
            finish_run(test);
            assert!(test.debug_bounds("results-sheet").is_some());
            results::tests::choose_entry(test, "results-tab-earlier");
            draw(test);
            assert!(test.debug_bounds("results-earlier").is_some());
            assert!(
                test.debug_bounds("run-results-output-normalized_label")
                    .is_none()
            );
            let generation = |test: &mut VisualTestContext| {
                studio.read_with(test, |s, _| s.in_memory_generation)
            };
            // Until now Stop was in this place: a late press starts nothing.
            {
                let button = "runtime-v1-run";
                let started = generation(test);
                let at = test.debug_bounds(button).unwrap().center();
                test.simulate_click(at, Modifiers::default());
                test.simulate_click(at, Modifiers::default());
                draw(test);
                assert_eq!(generation(test), started, "{button}");
                test.executor().advance_clock(Duration::from_millis(700));
                draw(test);
                let at = test.debug_bounds(button).unwrap().center();
                test.simulate_click(at, Modifiers::default());
                finish_run(test);
                assert_eq!(generation(test), started + 1, "{button}");
                assert!(test.debug_bounds("results-sheet").is_some());
                let succeeded = Some(runtime_v1::Terminal::Succeeded);
                let ended = |s: &Studio, _: &App| s.last_report().map(|r| r.terminal);
                assert_eq!(studio.read_with(test, ended), succeeded);
            }
            // A visit that lost its worker has no report: nobody knows what it
            // did, so one press on the bar does not run the draft again.
            open_run_setup(&studio, test);
            draw(test);
            let hold = studio.read_with(test, |s, _| {
                s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
            });
            hold.set(true);
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap().center();
            test.simulate_click(submit, Modifiers::default());
            draw(test);
            let started = generation(test);
            studio.update_in(test, |s, _, c| {
                let panel = s.in_memory.as_mut().unwrap();
                panel.active.as_mut().unwrap().disconnected = true;
                c.notify();
            });
            draw(test);
            let run = test.debug_bounds("runtime-v1-run").unwrap().center();
            test.simulate_click(run, Modifiers::default());
            draw(test);
            studio.read_with(test, |s, _| {
                assert_eq!(s.in_memory_generation, started);
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                assert!(active.disconnected);
            });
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
                assert!(s.last_report().is_none());
            });
            draw(test);
            open_run_setup(&studio, test);
            draw(test);
            test.simulate_keystrokes("escape");
            draw(test);
        }
    }
    #[gpui::test]
    fn runtime_run_requests_only_exact_referenced_text_inputs_and_executes_them(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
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
            let dialog = test
                .debug_bounds("runtime-v1-dialog")
                .expect("the questions before the run");
            let setup_reading = test.debug_bounds("runtime-v1-setup-aperture").unwrap();
            questions::read_first(test);
            let launch_control = test.debug_bounds("runtime-v1-submit").unwrap();
            assert!(
                setup_reading.bottom() <= launch_control.top()
                    && launch_control.bottom() <= dialog.bottom()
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
            let compact_dialog = test.debug_bounds("runtime-v1-dialog").unwrap();
            let compact_reading = test.debug_bounds("runtime-v1-setup-aperture").unwrap();
            questions::read_first(test);
            let compact_launch = test.debug_bounds("runtime-v1-submit").unwrap();
            assert!(
                compact_reading.size.height > px(0.)
                    && compact_reading.bottom() <= compact_launch.top()
            );
            assert!(
                compact_launch.bottom() <= compact_dialog.bottom()
                    && compact_dialog.bottom() <= px(320.)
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
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Modifiers::default());
            for _ in 0..10 {
                test.executor().advance_clock(Duration::from_millis(20));
                draw(test);
                if test.debug_bounds("result-value").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("result-value").is_some());
            assert!(test.update(|w, _| {
                crate::ui::spoken(w.debug_a11y_tree_json()).contains("Đơn-2026-08")
            }));
            // What was entered has its own place, in the order of the fields,
            // and names nothing that the run did not ask for.
            assert!(test.debug_bounds("run-results-sent-inputs").is_none());
            let list = test.debug_bounds("results-list").unwrap();
            let answers = test.debug_bounds("result-answers").unwrap().center();
            if !list.contains(&answers) {
                test.simulate_event(gpui::ScrollEvent {
                    position: list.center(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), list.center().y - answers.y)),
                    ..Default::default()
                });
                draw(test);
            }
            let answers = test.debug_bounds("result-answers").unwrap().center();
            assert!(list.contains(&answers), "Answers is reachable in the dock");
            test.simulate_click(answers, Modifiers::default());
            draw(test);
            assert!(test.debug_bounds("run-results-sent-inputs").is_some());
            let source = test.debug_bounds("run-results-input-source").unwrap();
            let replacement = test.debug_bounds("run-results-input-replacement").unwrap();
            assert!(source.bottom() <= replacement.top());
            assert!(test.debug_bounds("run-results-input-unused_flag").is_none());
            test.update(|w, c| {
                assert!(crate::ui::spoken(w.debug_a11y_tree_json()).contains("Đơn/2026/08"));
                let report = studio.read(c).last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            });
            assert_eq!(studio.read_with(test, snapshot), before);
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("result-value").is_none());
            assert!(test.debug_bounds("run-results-sent-inputs").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }

    #[gpui::test]
    fn r4_native_run_value_preview_escapes_controls_and_edge_spaces_from_actual_output(
        app: &mut TestAppContext,
    ) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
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
                if test.debug_bounds("result-value").is_some() {
                    break;
                }
            }
            assert!(test.debug_bounds("result-value").is_some());
            test.update(|w, c| {
                let s = studio.read(c);
                let report = s.last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert!(matches!(
                    report.outputs.as_slice(),
                    [(output, Value::Text(value))] if output == &id("result") && value == actual
                ));
                let ax = w.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&ax).unwrap();
                let preview = format!("··{}··", run_results::readable(actual.trim()));
                assert!(preview.contains("U+202E") && preview.contains("Đơn-2026"));
                let safe = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| node["aria"]["label"] == preview.as_str());
                assert!(
                    safe,
                    "the value is read with its signs spelled out: {preview}"
                );
                assert!(!ax.contains('\u{202e}'));
                assert_eq!(snapshot(s, c), before);
            });
            test.simulate_keystrokes("escape");
            draw(test);
            assert!(test.debug_bounds("result-value").is_none());
            assert_eq!(studio.read_with(test, snapshot), before);
        }
    }
}
