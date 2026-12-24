//! Private Studio Runtime V1 Results presentation, not the Runtime bridge.
//!
//! The host lends the current snapshot for each render and withdraws it on
//! replacement or revocation. Draft Test is a separate view.
use super::{button, run_rows, settings::dialog_shell};
use crate::{
    catalog::{Locale, Msg},
    style::{Theme, metrics},
};
use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, FontWeight, Pixels, Role, ScrollHandle, Stateful,
    Window, div, point, prelude::*, px, rgb,
};
use lensweft_runtime::run_control::{Connection, RunIdentity, Status, StopProgress, TerminalKind};
use lensweft_runtime::runtime_v1::{
    Failure, LogLevel, Phase, RunReport, Terminal as NativeTerminal, Value,
};
use lensweft_runtime::{
    ReadError,
    limits::{Excess, Quantity},
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

#[path = "run_reader.rs"]
mod reader;
use reader::Subject;
pub(super) use reader::{OnPage, PageStep, Placed};

const HISTORY_LIMIT: usize = 8;
const HISTORY_INPUT_LIMIT: usize = 24;
const TEXT_CHARACTER_LIMIT: usize = 160;
// An uncomplicated accepted success can put real step states first.
// Every other terminal keeps preflight and diagnostic ahead of the content.
// Use the same exact report/Stop rule for rendering and focus-driven reveal.
pub(super) fn native_summary_outer_slot(report: &RunReport, stop: StopProgress) -> usize {
    if report.terminal == NativeTerminal::Succeeded && stop == StopProgress::Unrequested {
        0
    } else {
        2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    Unreported,
    Ready,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Unreported,
    /// An explicit live observation, not inferred from a connection.
    #[cfg(test)]
    Running,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Diagnostic {
    NoReport,
    Protected,
    BusinessException,
    PreflightRefused,
    UnsupportedAction,
    InputsUnavailable,
    RevisionChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Output {
    Unreported,
    /// Type metadata only; it conveys no permission to see any text.
    BoundText,
}

/// Borrowed display data supplied only by the exact run-local inspection
/// host. This DTO is not evidence of authority; it cannot acquire a grant
/// or turn a BoundText indicator into a value.
pub(super) struct InspectionText<'a> {
    pub(super) identity: RunIdentity,
    pub(super) intermediate: Option<&'a str>,
    pub(super) final_value: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Milestone {
    #[cfg(test)]
    Running,
    #[cfg(test)]
    Terminal(TerminalKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HistoryRow {
    pub(super) identity: RunIdentity,
    pub(super) milestone: Milestone,
}

pub(super) struct Report<'a> {
    pub(super) status: Status,
    pub(super) gate: Gate,
    pub(super) progress: Progress,
    pub(super) diagnostic: Diagnostic,
    pub(super) output: Output,
    pub(super) inspection: Option<InspectionText<'a>>,
    /// Owner-projected recent-first rows, not a persistent log.
    pub(super) recent: &'a [HistoryRow],
}

pub(super) enum Source<'a> {
    Report(Report<'a>),
    #[cfg(test)]
    Fixture(Report<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Availability {
    SelectionChanged,
    Current,
    #[cfg(test)]
    Fixture,
}

struct Projection<'a> {
    availability: Availability,
    report: Option<Report<'a>>,
    history: Vec<Milestone>,
}

impl<'a> Projection<'a> {
    fn current(selected: Option<RunIdentity>, source: Source<'a>) -> Self {
        let (availability, report) = match source {
            Source::Report(report) => (Availability::Current, Some(report)),
            #[cfg(test)]
            Source::Fixture(report) => (Availability::Fixture, Some(report)),
        };
        let mut result = Self {
            availability,
            report: None,
            history: Vec::new(),
        };
        let Some(report) = report else {
            return result;
        };
        if selected != Some(report.status.identity) {
            result.availability = Availability::SelectionChanged;
            return result;
        }
        result.history = report
            .recent
            .iter()
            .take(HISTORY_INPUT_LIMIT)
            .filter(|row| {
                row.identity == report.status.identity && valid_history(report.gate, row.milestone)
            })
            .take(HISTORY_LIMIT)
            .map(|row| row.milestone)
            .collect();
        result.report = Some(report);
        result
    }
}

#[cfg(test)]
fn valid_history(gate: Gate, milestone: Milestone) -> bool {
    !(gate == Gate::Refused && milestone == Milestone::Terminal(TerminalKind::Completed))
}

#[cfg(not(test))]
fn valid_history(_: Gate, milestone: Milestone) -> bool {
    match milestone {}
}

impl Report<'_> {
    fn displayable_text(&self) -> (Option<&str>, Option<&str>) {
        let Some(snapshot) = self.inspection.as_ref().filter(|snapshot| {
            snapshot.identity == self.status.identity
                && self.gate == Gate::Ready
                && self.status.connection == Connection::Connected
        }) else {
            return (None, None);
        };
        match self.status.terminal.map(|terminal| terminal.kind) {
            Some(TerminalKind::Completed) => (
                snapshot.intermediate,
                if self.output == Output::BoundText {
                    snapshot.final_value
                } else {
                    None
                },
            ),
            #[cfg(test)]
            None if self.progress == Progress::Running => (snapshot.intermediate, None),
            _ => (None, None),
        }
    }
}

fn bounded_text(text: &str) -> (String, bool) {
    let mut chars = text.chars();
    let mut rendered = String::new();
    for character in chars.by_ref().take(TEXT_CHARACTER_LIMIT) {
        // A granted Text value is still data, not a control sequence or a
        // right-to-left formatting instruction for the surrounding surface.
        if character.is_control()
            || matches!(
                character,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        {
            rendered.extend(character.escape_unicode());
        } else {
            rendered.push(character);
        }
    }
    (rendered, chars.next().is_some())
}

fn label(locale: Locale, en: &'static str, vi: &'static str) -> &'static str {
    locale.label(Msg::Source(en, vi))
}

fn terminal_label(locale: Locale, kind: TerminalKind) -> &'static str {
    match kind {
        TerminalKind::Completed => label(locale, "Completed", "Đã hoàn tất"),
        TerminalKind::ObservedStop => label(locale, "Stopped", "Đã dừng"),
        TerminalKind::Cancelled => label(locale, "Cancelled", "Đã hủy"),
        TerminalKind::TimedOut => label(locale, "Timed out", "Đã hết thời gian"),
        TerminalKind::Refused => label(locale, "Refused", "Bị từ chối"),
        TerminalKind::StaleRevision => label(locale, "Revision changed", "Phiên bản đã thay đổi"),
    }
}

fn status_label(locale: Locale, report: &Report<'_>) -> &'static str {
    if report.progress == Progress::Failed {
        return label(locale, "Failed", "Thất bại");
    }
    if let Some(terminal) = report.status.terminal {
        if report.gate == Gate::Refused && terminal.kind == TerminalKind::Completed {
            return label(
                locale,
                "The run reports disagree, so the result is hidden",
                "Các báo cáo của lượt chạy không khớp nên kết quả được ẩn",
            );
        }
        return terminal_label(locale, terminal.kind);
    }
    match (report.status.connection, report.progress, report.gate) {
        (Connection::Disconnected, _, _) => label(
            locale,
            "Connection lost; the result is not known",
            "Mất kết nối; chưa biết kết quả",
        ),
        (_, _, Gate::Refused) => label(locale, "Cannot run yet", "Chưa chạy được"),
        #[cfg(test)]
        (_, Progress::Running, Gate::Ready) => label(locale, "Running", "Đang chạy"),
        (_, _, Gate::Ready) => label(
            locale,
            "Checked; no start reported",
            "Đã kiểm tra; chưa có báo cáo bắt đầu chạy",
        ),
        _ => label(locale, "No progress yet", "Chưa có tiến độ"),
    }
}

fn diagnostic_label(locale: Locale, diagnostic: Diagnostic) -> &'static str {
    match diagnostic {
        Diagnostic::NoReport => label(
            locale,
            "No problems reported",
            "Không có vấn đề nào được báo",
        ),
        Diagnostic::Protected => label(
            locale,
            "Diagnostic details withheld",
            "Đã ẩn chi tiết chẩn đoán",
        ),
        Diagnostic::BusinessException => label(
            locale,
            "The workflow ended itself with a business exception",
            "Quy trình tự kết thúc bằng một ngoại lệ nghiệp vụ",
        ),
        Diagnostic::PreflightRefused => label(
            locale,
            "The check before the run found a problem",
            "Kiểm tra trước khi chạy phát hiện vấn đề",
        ),
        Diagnostic::UnsupportedAction => label(
            locale,
            "This version cannot run one of the actions",
            "Phiên bản này chưa chạy được một hành động",
        ),
        Diagnostic::InputsUnavailable => label(
            locale,
            "Required run inputs were unavailable",
            "Thiếu đầu vào bắt buộc của lượt chạy",
        ),
        Diagnostic::RevisionChanged => label(
            locale,
            "The selected revision changed",
            "Phiên bản đã chọn bị thay đổi",
        ),
    }
}

fn output_label(locale: Locale, output: Output, has_final: bool) -> &'static str {
    match output {
        Output::Unreported => label(locale, "Output not reported", "Chưa ghi nhận đầu ra"),

        Output::BoundText if has_final => {
            label(locale, "Final output: Text", "Đầu ra cuối: Văn bản")
        }
        Output::BoundText => label(
            locale,
            "Text bound; value withheld",
            "Đã gán Văn bản; giá trị được ẩn",
        ),
    }
}

#[cfg(test)]
fn milestone_label(locale: Locale, milestone: Milestone) -> &'static str {
    match milestone {
        #[cfg(test)]
        Milestone::Running => label(locale, "Running", "Đang chạy"),
        #[cfg(test)]
        Milestone::Terminal(kind) => terminal_label(locale, kind),
    }
}

#[cfg(not(test))]
fn milestone_label(_: Locale, milestone: Milestone) -> &'static str {
    match milestone {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum NativeTab {
    #[default]
    Summary,
    Values,
    Debugger,
    History,
}

impl NativeTab {
    const ALL: [Self; 4] = [Self::Summary, Self::Values, Self::Debugger, Self::History];

    fn index(self) -> usize {
        match self {
            Self::Summary => 0,
            Self::Values => 1,
            Self::Debugger => 2,
            Self::History => 3,
        }
    }
    fn selector(self) -> &'static str {
        match self {
            Self::Summary => "run-dock-summary",
            Self::Values => "run-dock-values",
            Self::Debugger => "run-dock-debugger",
            Self::History => "run-dock-history",
        }
    }
    fn caption(self, locale: Locale) -> &'static str {
        match self {
            Self::Summary => label(locale, "Summary", "Tóm tắt"),
            Self::Values => label(locale, "Values", "Giá trị"),
            Self::Debugger => label(locale, "Debugger", "Gỡ lỗi"),
            Self::History => label(locale, "History", "Lịch sử"),
        }
    }
}

pub(super) struct Controls {
    pub(super) reading: FocusHandle,
    pub(super) back: FocusHandle,
    pub(super) scroll: ScrollHandle,
    // One scroll handle per tab, all scoped to this presentation visit.
    // Switching keeps reading context without retaining another report.
    tab_scrolls: [ScrollHandle; 4],
    pub(super) section: NativeTab,
    pub(super) sections: [FocusHandle; 4],
    reader: reader::Reader,
    pub(super) export_save: FocusHandle,
    pub(super) export_copy: FocusHandle,
}

impl Controls {
    /// Create these for one presentation visit, not for a reused run id.
    pub(super) fn new(cx: &App) -> Self {
        let tab_scrolls = std::array::from_fn(|_| ScrollHandle::new());
        Self {
            reading: cx.focus_handle().tab_stop(true),
            back: cx.focus_handle().tab_stop(true),
            scroll: tab_scrolls[NativeTab::Summary.index()].clone(),
            tab_scrolls,
            section: NativeTab::Summary,
            sections: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            reader: reader::Reader::new(cx),
            export_save: cx.focus_handle().tab_stop(true),
            export_copy: cx.focus_handle().tab_stop(true),
        }
    }

    pub(super) fn select_tab(&mut self, tab: NativeTab) {
        self.close_reader();
        if self.section != tab {
            self.section = tab;
            // GPUI clamps its exact tracked handle to the newly measured
            // layout during prepaint. No delayed callback or stale offset
            // can be applied to a different presentation visit.
            self.scroll = self.tab_scrolls[tab.index()].clone();
        }
    }

    pub(super) fn tab_focus(&self, tab: NativeTab) -> &FocusHandle {
        &self.sections[tab.index()]
    }
}

fn stable_element(
    name: &'static str,
    focus: &FocusHandle,
    selected: Option<RunIdentity>,
) -> ElementId {
    let mut hasher = DefaultHasher::new();
    ElementId::from(focus).hash(&mut hasher);
    if let Some(identity) = selected {
        identity.run.hash(&mut hasher);
        identity.attempt.hash(&mut hasher);
        identity.revision.hash(&mut hasher);
    }
    ElementId::NamedInteger(name.into(), hasher.finish())
}

pub(super) fn scroll_reading(scroll: &ScrollHandle, key: &str, w: &mut Window) -> bool {
    let span = scroll.bounds().size.height;
    let max = scroll.max_offset().y;
    let offset = scroll.offset();
    let page = (span - px(metrics::BUTTON)).max(px(metrics::BUTTON));
    let proposed: Pixels = match key {
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "home" => px(0.),
        "end" => -max,
        _ => return false,
    };
    if span > px(0.) {
        let y = proposed.clamp(-max, px(0.));
        if y != offset.y {
            scroll.set_offset(point(offset.x, y));
            w.refresh();
        }
    }
    true
}

fn text_card(
    id: &'static str,
    title: &'static str,
    text: &str,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let (text, clipped) = bounded_text(text);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Group)
        .aria_label(title)
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .border_1()
        .border_color(rgb(theme.border))
        .rounded(px(metrics::DIALOG_RADIUS))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .child(if text.is_empty() {
                    label(locale, "Empty Text value", "Giá trị Văn bản trống").to_owned()
                } else {
                    text
                }),
        )
        .when(clipped, |card| {
            card.child(div().text_color(rgb(theme.muted)).child(label(
                locale,
                "Preview limited to 160 characters",
                "Xem trước tối đa 160 ký tự",
            )))
        })
}

/// The visible text is an escaped preview; `spoken` is exactly the same string
/// except for an empty value, which is named instead of rendered as quotes.
fn value_text(
    id: impl Into<ElementId>,
    preview: &crate::value_preview::Preview,
    locale: Locale,
) -> AnyElement {
    let (visible, spoken) = if preview.bytes == 0 {
        let empty = label(locale, "Empty Text value", "Giá trị Văn bản trống");
        (empty.to_owned(), empty.to_owned())
    } else {
        (preview.visible.clone(), preview.spoken.clone())
    };
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(spoken)
        .child(visible)
        .into_any_element()
}

/// Compact on screen, complete for assistive technology.
fn byte_size(id: impl Into<ElementId>, bytes: usize, locale: Locale, theme: Theme) -> AnyElement {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(utf8_caption(locale, bytes))
        .flex_none()
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(theme.muted))
        .child(format!("{} B", locale.quantity(bytes)))
        .into_any_element()
}

fn clipped_note(locale: Locale, theme: Theme) -> Div {
    run_rows::note(
        theme,
        label(
            locale,
            "Preview limited to 160 characters",
            "Xem trước tối đa 160 ký tự",
        ),
    )
    .px_2()
}

fn utf8_caption(locale: Locale, bytes: usize) -> String {
    format!(
        "{} {} (UTF-8)",
        locale.quantity(bytes),
        label(locale, "bytes", "byte")
    )
}

/// Bounded Studio-owned display receipt of the actual input passed to the
/// coordinator. This is not a Runtime output, grant, raw-value store or
/// clipboard source. Payloads are discarded with the exact run visit.
pub(super) struct SentInput {
    id: lensweft_editor::Id,
    name: String,
    kind: &'static str,
    preview: crate::value_preview::Preview,
}

impl SentInput {
    pub(super) fn capture(
        id: lensweft_editor::Id,
        name: &str,
        kind: &'static str,
        value: &str,
    ) -> Self {
        let (name, _) = bounded_text(name);
        Self {
            id,
            name,
            kind,
            preview: crate::value_preview::preview_text(value, TEXT_CHARACTER_LIMIT),
        }
    }
}

pub(super) fn render_sent_inputs(
    inputs: &[SentInput],
    visible: bool,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let title = label(
        locale,
        "Inputs sent to the run",
        "Đầu vào đã gửi cho lượt chạy",
    );
    let boundary = label(
        locale,
        "What you entered for this run. These are not results.",
        "Giá trị bạn nhập cho lượt chạy này. Đây không phải kết quả.",
    );
    let mut group = div()
        .id("run-results-sent-inputs")
        .debug_selector(|| "run-results-sent-inputs".into())
        .role(Role::List)
        .aria_label(title)
        .aria_description(boundary)
        .flex()
        .flex_col()
        .min_w_0()
        .child(run_rows::heading(theme, title, None));
    if !visible {
        return group.child(
            div()
                .id("run-results-sent-inputs-withheld")
                .role(Role::Status)
                .px_2()
                .text_color(rgb(theme.muted))
                .child(label(
                    locale,
                    "Submitted input previews withheld",
                    "Đã ẩn bản xem trước đầu vào đã gửi",
                )),
        );
    }
    if inputs.is_empty() {
        return group.child(
            div()
                .id("run-results-sent-inputs-empty")
                .role(Role::Status)
                .px_2()
                .text_color(rgb(theme.muted))
                .child(label(
                    locale,
                    "No workflow Inputs were sent",
                    "Không gửi đầu vào quy trình nào",
                )),
        );
    }
    for input in inputs {
        let id = input.id.as_str();
        let selector = format!("run-results-input-{id}");
        group = group
            .child(
                run_rows::ValueRow {
                    selector: selector.clone(),
                    caption: input.name.clone(),
                    id: id.to_owned(),
                    kind: input.kind,
                    value: value_text(
                        format!("run-results-input-preview-{id}"),
                        &input.preview,
                        locale,
                    ),
                    size: Some(byte_size(
                        format!("run-results-input-bytes-{id}"),
                        input.preview.bytes,
                        locale,
                        theme,
                    )),
                    state: (label(locale, "Sent", "Đã gửi"), theme.muted),
                }
                .view(theme, selector),
            )
            .when(input.preview.truncated, |group| {
                group.child(clipped_note(locale, theme))
            });
    }
    group
}

/// R4 session-lifetime archive of exact observed terminal metadata only.
/// No RunReport, event payload, value, duration or persistence is retained.
pub(super) struct RunHistory {
    session: Rc<()>,
    entries: Vec<AttemptMetadata>,
}

#[derive(Clone, Copy)]
struct AttemptMetadata {
    generation: u64,
    revision: u64,
    terminal: NativeTerminal,
    /// A Try went on after a failure.
    passed_errors: bool,
    stop_requested: bool,
}

impl RunHistory {
    pub(super) fn record(
        archive: &mut Option<Self>,
        session: &Rc<()>,
        report: &RunReport,
        stop_requested: bool,
    ) {
        Self::record_metadata(
            archive,
            session,
            AttemptMetadata {
                generation: report.generation,
                revision: report.revision,
                terminal: report.terminal,
                passed_errors: report.caught.iter().any(|caught| caught.gave_up > 0),
                stop_requested,
            },
        );
    }

    fn record_metadata(archive: &mut Option<Self>, session: &Rc<()>, entry: AttemptMetadata) {
        if archive
            .as_ref()
            .is_none_or(|a| !Rc::ptr_eq(&a.session, session))
        {
            *archive = Some(Self {
                session: session.clone(),
                entries: Vec::new(),
            });
        }
        let archive = archive.as_mut().expect("current session archive");
        if archive
            .entries
            .iter()
            .any(|previous| previous.generation == entry.generation)
        {
            return;
        }
        archive.entries.insert(0, entry);
        archive.entries.truncate(HISTORY_LIMIT);
    }

    pub(super) fn current<'a>(archive: &'a Option<Self>, session: &Rc<()>) -> Option<&'a Self> {
        archive.as_ref().filter(|a| Rc::ptr_eq(&a.session, session))
    }

    pub(super) fn to_view(archive: Option<&Self>, locale: Locale, theme: Theme) -> Stateful<Div> {
        let title = label(
            locale,
            "Recent runs · since this workflow was opened",
            "Các lượt gần đây · từ khi mở quy trình",
        );
        let mut group = div()
            .id("run-session-history")
            .debug_selector(|| "run-session-history".into())
            .role(Role::List)
            .aria_label(title)
            .aria_description(label(
                locale,
                "Only how each run ended is kept, not its time or values.",
                "Chỉ giữ cách mỗi lượt kết thúc, không giữ thời gian hay giá trị.",
            ))
            .flex()
            .flex_col()
            .min_w_0()
            .child(run_rows::heading(
                theme,
                label(locale, "Recent attempts", "Các lượt gần đây"),
                Some(label(
                    locale,
                    "since this workflow was opened",
                    "từ khi mở quy trình",
                )),
            ));
        let entries = archive.map_or(&[][..], |a| a.entries.as_slice());
        if entries.is_empty() {
            return group.child(
                div()
                    .id("run-session-history-empty")
                    .role(Role::Status)
                    .child(label(
                        locale,
                        "No finished runs yet",
                        "Chưa có lượt chạy nào kết thúc",
                    )),
            );
        }
        for entry in entries {
            let (outcome, tone) = match entry.terminal {
                NativeTerminal::Succeeded if entry.stop_requested => (
                    label(locale, "Succeeded · withheld", "Thành công · đã ẩn"),
                    theme.warning,
                ),
                NativeTerminal::Succeeded if entry.passed_errors => (
                    label(
                        locale,
                        "Succeeded · went on after an error",
                        "Thành công · đã đi tiếp sau lỗi",
                    ),
                    theme.warning,
                ),
                NativeTerminal::Succeeded => {
                    (label(locale, "Succeeded", "Thành công"), theme.success)
                }
                NativeTerminal::Rejected(_) => {
                    (label(locale, "Rejected", "Bị từ chối"), theme.warning)
                }
                NativeTerminal::Failed(Failure::BusinessException) => (
                    label(
                        locale,
                        "Ended: business exception",
                        "Kết thúc: ngoại lệ nghiệp vụ",
                    ),
                    theme.warning,
                ),
                NativeTerminal::Failed(_) => (label(locale, "Failed", "Thất bại"), theme.danger),
                NativeTerminal::Stopped => (label(locale, "Stopped", "Đã dừng"), theme.muted),
                NativeTerminal::Cancelled => (label(locale, "Cancelled", "Đã hủy"), theme.muted),
                NativeTerminal::TimedOut => {
                    (label(locale, "Timed out", "Hết thời gian"), theme.warning)
                }
            };
            let mut caption = format!(
                "{} #{} · {} {}",
                label(locale, "Run", "Lượt chạy"),
                entry.generation,
                label(locale, "revision", "phiên bản"),
                entry.revision
            );
            if entry.stop_requested {
                caption.push_str(" · ");
                caption.push_str(label(locale, "Stop requested", "Đã yêu cầu dừng"));
            }
            let selector = format!("run-history-attempt-{}", entry.generation);
            group = group.child(
                run_rows::row(selector.clone(), selector, format!("{caption} · {outcome}"))
                    .child(div().flex_1().min_w_0().whitespace_normal().child(caption))
                    .child(run_rows::badge(theme, outcome, tone)),
            );
        }
        group
    }
}

pub(super) struct NativeReport<'a> {
    pub(super) identity: RunIdentity,
    pub(super) report: &'a RunReport,
    pub(super) stop: StopProgress,
    pub(super) outputs_visible: bool,
    /// The log and the business reason. Unlike results they survive a Stop.
    pub(super) log_visible: bool,
    pub(super) sent_inputs: &'a [SentInput],
    pub(super) inputs_visible: bool,
    pub(super) history: Option<&'a RunHistory>,
    /// Current authored declarations: display names only, never values.
    pub(super) variables: &'a [lensweft_editor::Variable],
    /// Authored step titles by exact ID, from the accepted Summary.
    pub(super) titles: Vec<(lensweft_editor::Id, String)>,
    /// A failure inside a loop: its step and item, or the loop and its limit.
    pub(super) loop_failure: Option<String>,
    /// Room for Return to editing beside the tabs instead of a footer row.
    pub(super) inline_back: bool,
    pub(super) on_page: OnPage,
    pub(super) export: Option<super::result_export::Toolbar>,
}

impl NativeReport<'_> {
    /// Names may repeat. Add the ID only when the name alone is ambiguous.
    fn output_name(&self, id: &lensweft_editor::Id) -> String {
        let name_of = |id| {
            self.variables
                .iter()
                .find(|variable| &variable.id == id)
                .map(|variable| variable.name.as_str())
                .filter(|name| !name.is_empty())
        };
        let Some(name) = name_of(id) else {
            return id.as_str().to_owned();
        };
        let (shown, _) = bounded_text(name);
        if self
            .report
            .outputs
            .iter()
            .any(|(other, _)| other != id && name_of(other) == Some(name))
        {
            format!("{shown} · {}", id.as_str())
        } else {
            shown
        }
    }

    fn step_title(&self, id: &lensweft_editor::Id) -> String {
        self.titles
            .iter()
            .find(|(step, _)| step == id)
            .map_or_else(|| id.as_str().to_owned(), |(_, title)| title.clone())
    }
}

fn native_tab_bar(
    native: &NativeReport<'_>,
    controls: &Controls,
    locale: Locale,
    theme: Theme,
    on_tab: impl Fn(NativeTab, &FocusHandle, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let pick = Rc::new(on_tab);
    let count = if native.report.terminal == NativeTerminal::Succeeded
        && native.outputs_visible
        && native.stop == StopProgress::Unrequested
    {
        native.report.outputs.len()
    } else {
        0
    };
    let identity = native.identity;
    div()
        .id("run-dock-tabs")
        .debug_selector(|| "run-dock-tabs".into())
        .role(Role::TabList)
        .aria_label(label(locale, "Run views", "Các chế độ lượt chạy"))
        .flex()
        .flex_wrap()
        .min_w_0()
        .gap_1()
        .children(NativeTab::ALL.into_iter().map(|tab| {
            let focus = controls.tab_focus(tab).clone();
            let keyboard_focus = focus.clone();
            let sections = controls.sections.clone();
            let click = pick.clone();
            let keyboard = pick.clone();
            let selector = tab.selector();
            let active = controls.section == tab;
            let caption = if tab == NativeTab::Values {
                format!("{} ({})", tab.caption(locale), locale.quantity(count))
            } else {
                tab.caption(locale).to_owned()
            };
            button(theme, stable_element(selector, &focus, Some(identity)))
                .debug_selector(move || selector.into())
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(caption)
                .aria_keyshortcuts("Left Right Home End Enter Space")
                .track_focus(&focus)
                .tab_stop(active)
                .relative()
                .px_2()
                .text_color(rgb(if active { theme.ink } else { theme.muted }))
                .when(active, |item| {
                    item.font_weight(FontWeight::SEMIBOLD)
                        .child(run_rows::tab_mark(theme))
                })
                .child(tab.caption(locale))
                .when(tab == NativeTab::Values && count > 0, |item| {
                    item.child(
                        div()
                            .px_1()
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .bg(rgb(theme.hover))
                            .text_size(px(metrics::CAPTION))
                            .child(locale.quantity(count)),
                    )
                })
                .capture_key_down(move |event, w, c| {
                    if !keyboard_focus.is_focused(w) || event.keystroke.modifiers.modified() {
                        return;
                    }
                    let index = match event.keystroke.key.as_str() {
                        "left" => (tab.index() + 3) % 4,
                        "right" => (tab.index() + 1) % 4,
                        "home" => 0,
                        "end" => 3,
                        "enter" | "space" => tab.index(),
                        _ => return,
                    };
                    w.prevent_default();
                    c.stop_propagation();
                    if !event.is_held {
                        keyboard(NativeTab::ALL[index], &sections[index], w, c);
                    }
                })
                .on_click(move |_, w, c| click(tab, &focus, w, c))
        }))
}

struct NativeDockChrome {
    tabs: Stateful<Div>,
    summary: Option<AnyElement>,
    summary_focus: Vec<FocusHandle>,
    wide_summary: bool,
}

fn native_diagnostic(failure: Option<Failure>, refused: bool) -> Diagnostic {
    match failure {
        Some(Failure::StaleRevision) => Diagnostic::RevisionChanged,
        Some(Failure::UnsupportedAction) => Diagnostic::UnsupportedAction,
        Some(Failure::MissingValue) => Diagnostic::InputsUnavailable,
        Some(Failure::BusinessException) => Diagnostic::BusinessException,
        Some(_) if refused => Diagnostic::PreflightRefused,
        Some(_) => Diagnostic::Protected,
        None => Diagnostic::NoReport,
    }
}

/// The run's own refusal or failure, in the same words as its Summary.
pub(super) fn native_problem(report: &RunReport, locale: Locale) -> Option<&'static str> {
    let (failure, refused) = match report.terminal {
        NativeTerminal::Rejected(reason) => (reason, true),
        NativeTerminal::Failed(reason) => (reason, false),
        NativeTerminal::TimedOut => {
            return Some(label(
                locale,
                "The run reached its time limit.",
                "Lượt chạy đã hết thời gian.",
            ));
        }
        NativeTerminal::Succeeded | NativeTerminal::Stopped | NativeTerminal::Cancelled => {
            return None;
        }
    };
    if failure == Failure::BusinessException {
        return Some(label(
            locale,
            "Ended: business exception",
            "Kết thúc: ngoại lệ nghiệp vụ",
        ));
    }
    Some(diagnostic_label(
        locale,
        native_diagnostic(Some(failure), refused),
    ))
}

pub(super) fn render_native_report(
    native: NativeReport<'_>,
    controls: &Controls,
    (locale, theme): (Locale, Theme),
    summary: Option<(AnyElement, Vec<FocusHandle>)>,
    wide_summary: bool,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
    on_tab: impl Fn(NativeTab, &FocusHandle, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let tabs = native_tab_bar(&native, controls, locale, theme, on_tab);
    let (summary, summary_focus) =
        summary.map_or((None, Vec::new()), |(view, focus)| (Some(view), focus));
    use lensweft_runtime::run_control::{Evidence, Terminal};
    let kind = |kind| {
        Some(Terminal {
            kind,
            evidence: Evidence::Adapter,
        })
    };
    let observed = if native.report.events.is_empty() {
        Gate::Unreported
    } else {
        Gate::Ready
    };
    let (gate, progress, terminal, failure) = match native.report.terminal {
        NativeTerminal::Succeeded => (
            Gate::Ready,
            Progress::Unreported,
            kind(TerminalKind::Completed),
            None,
        ),
        NativeTerminal::Rejected(reason) => (
            Gate::Refused,
            Progress::Unreported,
            kind(if reason == Failure::StaleRevision {
                TerminalKind::StaleRevision
            } else {
                TerminalKind::Refused
            }),
            Some(reason),
        ),
        NativeTerminal::Failed(reason) => (Gate::Ready, Progress::Failed, None, Some(reason)),
        NativeTerminal::Stopped => (
            observed,
            Progress::Unreported,
            kind(TerminalKind::ObservedStop),
            None,
        ),
        NativeTerminal::Cancelled => (
            observed,
            Progress::Unreported,
            kind(TerminalKind::Cancelled),
            None,
        ),
        NativeTerminal::TimedOut => (
            observed,
            Progress::Unreported,
            kind(TerminalKind::TimedOut),
            None,
        ),
    };
    let diagnostic = native_diagnostic(failure, gate == Gate::Refused);
    let report = Report {
        status: Status {
            identity: native.identity,
            connection: Connection::Connected,
            stop: native.stop,
            terminal,
        },
        gate,
        progress,
        diagnostic,
        output: if native
            .report
            .outputs
            .iter()
            .any(|(_, value)| matches!(value, Value::Text(_)))
        {
            Output::BoundText
        } else {
            Output::Unreported
        },
        inspection: None,
        recent: &[],
    };
    render_impl(
        Some(native.identity),
        Source::Report(report),
        controls,
        (locale, theme),
        Some(native),
        Some(NativeDockChrome {
            tabs,
            summary,
            summary_focus,
            wide_summary,
        }),
        on_back,
    )
}

// The native Runtime V1 report is observation-only. Reuse the existing
// disabled Stop accessibility treatment (no focus handle, no callback).
fn unavailable_debugger_controls(locale: Locale, theme: Theme) -> Stateful<Div> {
    let reason = label(
        locale,
        "Not available in this version",
        "Chưa có ở phiên bản này",
    );
    let actions = [
        ("run-debug-pause", label(locale, "Pause", "Tạm dừng")),
        (
            "run-debug-step-over",
            label(locale, "Step over", "Bước qua"),
        ),
        (
            "run-debug-step-into",
            label(locale, "Step into", "Bước vào"),
        ),
        ("run-debug-step-out", label(locale, "Step out", "Bước ra")),
        (
            "run-debug-run-to-cursor",
            label(locale, "Run to cursor", "Chạy đến vị trí chọn"),
        ),
    ];
    div().id("run-debug-unavailable-controls").debug_selector(|| "run-debug-unavailable-controls".into())
        .role(Role::Group).aria_label(label(locale, "Unavailable execution controls", "Điều khiển thực thi chưa có"))
        .flex().flex_col().min_w_0().gap_1()
        .child(div().flex().flex_wrap().gap_1().children(actions.into_iter().map(|(id,title)| {
            div().id(id).debug_selector(move || id.into()).role(Role::Button)
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                .aria_label(format!("{title} · {reason}")).aria_description(reason)
                .text_color(rgb(theme.muted)).text_size(px(metrics::CAPTION))
                .bg(rgb(theme.hover)).rounded(px(metrics::CONTROL_RADIUS)).cursor_not_allowed()
                .min_h(px(24.)).px_2().flex().items_center().child(title)
        })))
        .child(div().text_size(px(metrics::CAPTION)).text_color(rgb(theme.muted)).child(label(locale,
            "This version runs to the end or until you stop it. Pause and stepping are not available yet.",
            "Phiên bản này chạy đến hết hoặc khi bạn dừng. Chưa có tạm dừng và chạy từng bước.")))
}

/// List exact adapter profiles, never infer availability from Studio authoring.
fn supported_actions(locale: Locale) -> String {
    let profiles = lensweft_catalog::ENTRIES
        .iter()
        .flat_map(|entry| {
            // The catalog currently carries v1 and v2 profiles for the same ID.
            [1, 2]
                .into_iter()
                .filter(move |&version| super::library::runs_action(entry.id, version))
                .map(move |version| format!("{} v{version}", entry.id))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let heading = label(
        locale,
        "Check both If branches. Supported in-memory actions",
        "Kiểm tra cả hai nhánh If. Các thao tác hỗ trợ chạy trong bộ nhớ",
    );
    format!("{heading}: {profiles}")
}

/// One wording for the live observer and the terminal trace. A loop's own
/// event names its item number and total.
pub(super) fn phase_label(phase: Phase, locale: Locale) -> gpui::SharedString {
    match phase {
        Phase::Started => label(locale, "Started", "Đã bắt đầu"),
        Phase::Completed => label(locale, "Completed", "Đã hoàn tất"),
        Phase::Iteration { number, total } => {
            return super::loop_progress::text(&[(number, total)], locale)
                .unwrap_or_default()
                .into();
        }
        Phase::Attempt { number, total } => {
            return match locale {
                Locale::En => format!("Attempt {number} of {total}"),
                Locale::Vi => format!("Lần thử {number}/{total}"),
            }
            .into();
        }
        Phase::Selected(lensweft_editor::Branch::Try | lensweft_editor::Branch::Catch) => {
            label(locale, "Went on after an error", "Đã đi tiếp sau lỗi")
        }
        Phase::Selected(lensweft_editor::Branch::Body) => {
            label(locale, "Loop iteration", "Lượt lặp")
        }
        Phase::Selected(lensweft_editor::Branch::Then) => {
            label(locale, "Took Yes", "Đã chọn nhánh Thì")
        }
        Phase::Selected(lensweft_editor::Branch::Else) => {
            label(locale, "Took No", "Đã chọn nhánh Khác")
        }
    }
    .into()
}

fn output_type(value: &Value) -> &'static str {
    match value {
        Value::Text(_) => "Text",
        Value::Boolean(_) => "Boolean",
        Value::Integer(_) => "Integer",
        Value::Date(_) => "Date",
        Value::Json(_) => "JSON",
        Value::ListText(_) => "List<Text>",
        Value::FilePath(_) => "FilePath",
        Value::FolderPath(_) => "FolderPath",
        Value::Record(_) => "Record",
        Value::Table(_) => "DataTable",
    }
}

/// A path as text, with every invisible formatting character spelled out.
pub(super) fn readable(path: &str) -> String {
    reader::readable(path, false)
}

/// Why a file cannot be used, for the setup before a run and the report after.
pub(super) fn file_message(error: ReadError, locale: Locale) -> String {
    let text = match error {
        ReadError::OverLimit(excess) => return excess_message(excess, locale),
        ReadError::Denied => label(
            locale,
            "Nobody confirmed this file for the run. Run again and choose it in Run setup.",
            "Chưa ai xác nhận tệp này cho lượt chạy. Hãy chạy lại và chọn tệp ở phần Thiết lập lượt chạy.",
        ),
        ReadError::Changed => label(
            locale,
            "The file changed while it was in use. None of it was kept. Choose it again.",
            "Tệp đã thay đổi trong lúc đang dùng. Không giữ lại nội dung nào. Hãy chọn lại tệp.",
        ),
        ReadError::TooLarge => label(
            locale,
            "This is too big for this version. A list of files can have 256 names and 8,192 bytes of paths. The data in an Excel file can unpack to 128 MB; save the sheet you need as its own file.",
            "Quá lớn đối với phiên bản này. Danh sách tệp có tối đa 256 tên và 8.192 byte đường dẫn. Dữ liệu trong tệp Excel giải nén tối đa 128 MB; hãy lưu riêng trang cần dùng thành một tệp.",
        ),
        ReadError::OutsideFolder => label(
            locale,
            "The path is outside the folder you chose for this step. Nothing was read. Choose a folder that contains it, or correct the path.",
            "Đường dẫn nằm ngoài thư mục bạn đã chọn cho bước này. Chưa đọc gì. Hãy chọn thư mục chứa nó hoặc sửa lại đường dẫn.",
        ),
        ReadError::InUse => label(
            locale,
            "Another program has the file open. Close it there, then try again.",
            "Tệp đang mở trong chương trình khác. Hãy đóng tệp ở đó rồi thử lại.",
        ),
        ReadError::InvalidName => label(
            locale,
            "A file in this folder has a name that is not valid text, so the list would be incomplete. Rename that file, then try again.",
            "Một tệp trong thư mục có tên không phải văn bản hợp lệ nên danh sách sẽ bị thiếu. Hãy đổi tên tệp đó rồi thử lại.",
        ),
        ReadError::InvalidEncoding { byte } => {
            let position = locale.quantity(byte + 1);
            return match locale {
                Locale::En => format!(
                    "The text cannot be read at byte {position}. Check the Encoding setting."
                ),
                Locale::Vi => {
                    format!("Không thể đọc văn bản tại byte {position}. Hãy kiểm tra mục Bảng mã.")
                }
            };
        }
        ReadError::EncodingMark => label(
            locale,
            "The file’s byte-order mark does not match the selected encoding, or is missing from a UTF-16 file. Check the Encoding setting.",
            "Dấu thứ tự byte không khớp với bảng mã đã chọn hoặc bị thiếu trong tệp UTF-16. Hãy kiểm tra mục Bảng mã.",
        ),
        ReadError::InvalidUtf8 => label(
            locale,
            "The file is not UTF-8 text. Save it as UTF-8, then try again.",
            "Tệp không phải văn bản UTF-8. Hãy lưu lại dạng UTF-8 rồi thử lại.",
        ),
        ReadError::CsvDelimiter(delimiter) => {
            let suggested = super::file_form::csv_delimiter_label(delimiter, locale);
            return match locale {
                Locale::En => format!(
                    "A comma makes one column of this file. Choose {suggested} in Delimiter and run again. If one column is right, choose Comma there."
                ),
                Locale::Vi => format!(
                    "Dấu phẩy chỉ tạo một cột từ tệp này. Hãy chọn {suggested} trong mục Dấu phân cách rồi chạy lại. Nếu một cột là đúng, hãy chọn dấu phẩy ở đó."
                ),
            };
        }
        ReadError::InvalidCsv => label(
            locale,
            "The file is not a valid CSV table. Check that it is not empty and that each quote is closed.",
            "Tệp không phải bảng CSV hợp lệ. Kiểm tra tệp không trống và mọi dấu nháy đều được đóng.",
        ),
        ReadError::CsvRow {
            line,
            cells,
            expected,
        } => {
            return match locale {
                Locale::En => format!(
                    "The row at line {line} of this CSV file has {cells} cells, and the first row has {expected}. Correct that line, or check the delimiter."
                ),
                Locale::Vi => format!(
                    "Dòng {line} của tệp CSV này có {cells} ô, còn dòng đầu có {expected} ô. Hãy sửa dòng đó, hoặc kiểm tra dấu phân cách."
                ),
            };
        }
        ReadError::CsvColumnName { column } => {
            return match locale {
                Locale::En => format!(
                    "Column {column} of this CSV file has no name, or the name of an earlier column. Give each column its own name in the first row."
                ),
                Locale::Vi => format!(
                    "Cột {column} của tệp CSV này không có tên, hoặc trùng tên một cột trước đó. Hãy đặt cho mỗi cột một tên riêng ở dòng đầu."
                ),
            };
        }
        ReadError::InvalidWorkbook => label(
            locale,
            "The file is not an .xlsx or .xls workbook that this version can read. It may be damaged or have a password.",
            "Tệp không phải sổ tính .xlsx hoặc .xls mà phiên bản này đọc được. Tệp có thể bị hỏng hoặc có mật khẩu.",
        ),
        ReadError::UnknownStructure => label(
            locale,
            "This workbook has a structure Excel does not write, so none of it was used. Open it in Excel, save it as a new .xlsx file, then choose that file.",
            "Sổ tính này có cấu trúc mà Excel không ghi ra nên không dùng nội dung nào. Hãy mở bằng Excel, lưu thành tệp .xlsx mới rồi chọn tệp đó.",
        ),
        ReadError::MissingSheet => label(
            locale,
            "The workbook has no sheet with this exact name. Compare Sheet in the step with the tabs in the file, including upper and lower case.",
            "Sổ tính không có trang nào mang đúng tên này. Hãy so Sheet trong bước với các thẻ trang trong tệp, kể cả chữ hoa và chữ thường.",
        ),
        ReadError::InvalidHeader => label(
            locale,
            "The first row to read must name every column, each name once. Correct the header, or enter a Range that starts at it.",
            "Dòng đầu tiên cần đọc phải đặt tên cho mọi cột, mỗi tên một lần. Hãy sửa dòng tiêu đề hoặc nhập Range bắt đầu từ dòng đó.",
        ),
        ReadError::Wait(_) => label(
            locale,
            "Opening the file took too long. Try again.",
            "Mở tệp mất quá nhiều thời gian. Hãy thử lại.",
        ),
        ReadError::UnverifiedPath
        | ReadError::InvalidBinding
        | ReadError::Unsupported
        | ReadError::Occupied => label(
            locale,
            "This cannot be opened safely. Choose an existing file or folder on a local disk, not a link, a whole drive or a network path.",
            "Không thể mở một cách an toàn. Hãy chọn tệp hoặc thư mục có sẵn trên ổ đĩa cục bộ, không phải liên kết, cả ổ đĩa hay đường dẫn mạng.",
        ),
    };
    text.to_owned()
}

/// What there is too much of, how much, and how much is allowed.
fn excess_message(excess: Excess, locale: Locale) -> String {
    let number = |value: u64| locale.quantity(usize::try_from(value).unwrap_or(usize::MAX));
    let (found, limit) = (number(excess.found), number(excess.limit));
    match (excess.what, locale) {
        (Quantity::DecodedBytes, Locale::En) => format!(
            "The decoded text has {found} bytes. This step reads at most {limit}. Split the file into smaller ones."
        ),
        (Quantity::DecodedBytes, Locale::Vi) => format!(
            "Văn bản sau giải mã có {found} byte. Bước này đọc tối đa {limit} byte. Hãy chia thành các tệp nhỏ hơn."
        ),
        (Quantity::FileBytes, Locale::En) => format!(
            "The file has {found} bytes. This step reads at most {limit}. Split the file into smaller ones."
        ),
        (Quantity::FileBytes, Locale::Vi) => format!(
            "Tệp có {found} byte. Bước này đọc tối đa {limit} byte. Hãy chia thành các tệp nhỏ hơn."
        ),
        (Quantity::TableColumns, Locale::En) => format!(
            "The table has {found} columns. One table can have at most {limit}. Remove columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableColumns, Locale::Vi) => format!(
            "Bảng có {found} cột. Một bảng có tối đa {limit} cột. Hãy bớt cột; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::TableCells, Locale::En) => format!(
            "The table would have {found} cells, empty ones included. One table can have at most {limit}. Use fewer rows or columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableCells, Locale::Vi) => format!(
            "Bảng sẽ có {found} ô, tính cả ô trống. Một bảng có tối đa {limit} ô. Hãy dùng ít dòng hoặc cột hơn; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::TableText, Locale::En) => format!(
            "The cells of the table would hold {found} bytes of text. One table can hold at most {limit}. Use fewer rows or columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableText, Locale::Vi) => format!(
            "Các ô của bảng sẽ chứa {found} byte văn bản. Một bảng chứa tối đa {limit} byte. Hãy dùng ít dòng hoặc cột hơn; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::RunData, Locale::En) => format!(
            "The files and tables of this run need about {found} bytes of memory. One run can use at most {limit}. Use smaller files or fewer steps that read files or make tables."
        ),
        (Quantity::RunData, Locale::Vi) => format!(
            "Các tệp và bảng của lượt chạy này cần khoảng {found} byte bộ nhớ. Một lượt chạy dùng tối đa {limit} byte. Hãy dùng tệp nhỏ hơn hoặc bớt bước đọc tệp hay tạo bảng."
        ),
    }
}

/// What to change after a file or table step refused its data.
pub(super) fn data_message(failure: Failure, locale: Locale) -> Option<String> {
    let text = match failure {
        Failure::File(error) => return Some(file_message(error, locale)),
        Failure::OverLimit(excess) => return Some(excess_message(excess, locale)),
        Failure::UnknownColumn => label(
            locale,
            "This step was saved without the names of its columns. Define the columns of its table, then choose them in the step again.",
            "Bước này được lưu mà không có tên cột. Hãy khai báo cột của bảng rồi chọn lại cột trong bước.",
        ),
        Failure::MissingColumn => label(
            locale,
            "The table has no text column with exactly the name this step uses. Choose the right file, correct its header, or change the column in the step.",
            "Bảng không có cột văn bản mang đúng tên mà bước này dùng. Hãy chọn đúng tệp, sửa dòng tiêu đề hoặc đổi cột trong bước.",
        ),
        Failure::UnfitCell => label(
            locale,
            "A column of a calculation has a cell that is not such a number or date, or a calculation would divide by a zero in it. Correct the cell, change how the step reads the column, or let the step pass over such cells.",
            "Một cột dùng để tính có ô không phải số hoặc ngày theo kiểu đã chọn, hoặc phép tính sẽ chia cho số 0 trong ô đó. Hãy sửa ô đó, đổi cách đọc cột, hoặc cho bước bỏ qua các ô như vậy.",
        ),
        Failure::ZeroDivisor => label(
            locale,
            "A calculation in this step would divide by zero. Give the value another number, or let the step leave such cells empty.",
            "Một phép tính trong bước này sẽ chia cho 0. Hãy đổi giá trị đó, hoặc cho bước để trống các ô như vậy.",
        ),
        Failure::OutOfRange => label(
            locale,
            "The formula of this step gives a number or a date that is too large or too small. Check its values.",
            "Công thức của bước này cho ra số hoặc ngày quá lớn hoặc quá nhỏ. Hãy kiểm tra các giá trị trong đó.",
        ),
        Failure::NotRepeatable => label(
            locale,
            "This step cannot be tried again by itself. Take it out of Try, or let Try run once.",
            "Bước này không thể tự chạy lại. Hãy đưa bước ra khỏi Thử, hoặc để Thử chạy một lần.",
        ),
        Failure::NoRow => label(
            locale,
            "No row of the table fits the rules of this step. Check the value it looks for, or let the step give another text when there is no such row.",
            "Không có dòng nào của bảng khớp quy tắc của bước này. Hãy kiểm tra giá trị cần tìm, hoặc cho bước trả về một văn bản khác khi không có dòng nào.",
        ),
        Failure::SeveralRows => label(
            locale,
            "More than one row of the table fits the rules of this step. Add a rule, or let the step take the first row.",
            "Có nhiều hơn một dòng của bảng khớp quy tắc của bước này. Hãy thêm quy tắc, hoặc cho bước lấy dòng đầu tiên.",
        ),
        Failure::UnfitValue => label(
            locale,
            "A rule of this If reads a value as a number or a date, and it is none. Correct the value or change how the rule reads it. If only an empty value is the reason, let an earlier rule catch it: \"is not empty\" where all rules must be true, \"is empty\" where any is enough.",
            "Một quy tắc của If này đọc giá trị dưới dạng số hoặc ngày, nhưng giá trị không phải vậy. Hãy sửa giá trị hoặc đổi cách đọc trong quy tắc. Nếu chỉ do giá trị trống, hãy đặt một quy tắc lên trước: \"không trống\" khi mọi quy tắc phải đúng, \"trống\" khi chỉ cần một quy tắc đúng.",
        ),
        Failure::ColumnCollision => label(
            locale,
            "The result would have two columns with one name. In a Join, choose which columns it adds; in another step, change the name there.",
            "Kết quả sẽ có hai cột trùng tên. Với Ghép bảng, hãy chọn các cột cần thêm; với bước khác, hãy đổi tên ở đó.",
        ),
        Failure::DuplicateKey => label(
            locale,
            "Join found the same key in several rows of one table. A Join that says how it compares needs each key once in its second table; an older one, in both. Remove the duplicates there, or change the step.",
            "Ghép bảng gặp cùng một khoá ở nhiều dòng của một bảng. Bước có cài đặt cách so sánh cần mỗi khoá một lần ở bảng thứ hai; bước kiểu cũ cần ở cả hai bảng. Hãy bỏ trùng ở đó, hoặc đổi cài đặt của bước.",
        ),
        Failure::UnsupportedOption("encoding") => label(
            locale,
            "Choose one of the listed encodings in Encoding. This version reads no other.",
            "Hãy chọn một bảng mã có trong mục Bảng mã. Phiên bản này chưa đọc bảng mã khác.",
        ),
        Failure::UnsupportedOption("delimiter") => label(
            locale,
            "Choose one of the listed delimiters in Delimiter. This version reads no other.",
            "Hãy chọn một dấu có trong mục Dấu phân cách. Phiên bản này chưa đọc dấu phân cách khác.",
        ),
        Failure::UnsupportedOption("sheet") => label(
            locale,
            "Type the sheet name in the step. This version does not take it from a variable.",
            "Nhập tên trang trực tiếp trong bước. Phiên bản này chưa lấy tên trang từ biến.",
        ),
        Failure::UnsupportedOption("range") => label(
            locale,
            "Type Range as cells, such as A1:D20, or whole columns, such as A:D, or clear it. This version does not take it from a variable.",
            "Nhập Range theo ô, ví dụ A1:D20, hoặc cả cột, ví dụ A:D, hoặc để trống. Phiên bản này chưa lấy Range từ biến.",
        ),
        _ => return None,
    };
    Some(text.to_owned())
}

/// The start of a text from the run, safe to show on one line.
fn excerpt(text: &str, cut: bool) -> String {
    let (mut shown, clipped) = bounded_text(text);
    if cut || clipped {
        shown.push('…');
    }
    shown
}

fn log_text(text: String) -> Div {
    div().min_w_0().whitespace_normal().child(text)
}

fn native_log(
    native: &NativeReport<'_>,
    controls: &Controls,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let heading = label(locale, "Run log", "Nhật ký lượt chạy");
    let log = &native.report.log;
    div()
        .id("run-results-log")
        .debug_selector(|| "run-results-log".into())
        .role(Role::List)
        .aria_label(heading)
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .child(run_rows::heading(theme, heading, None))
        .children(log.entries.iter().enumerate().map(|(index, entry)| {
            let level = match entry.level {
                LogLevel::Info => label(locale, "Info", "Thông tin"),
            };
            let title = native.step_title(&entry.node);
            let step = match entry.iteration {
                Some(item) => format!(
                    "{level} · {title} · {} {}",
                    label(locale, "Item", "Mục"),
                    locale.quantity(item)
                ),
                None => format!("{level} · {title}"),
            };
            let text = excerpt(&entry.text, entry.truncated);
            let offer = controls.offer(Subject::Log(index));
            let selector = format!("run-log-entry-{}", index + 1);
            div()
                .id(("run-log-entry", index))
                .debug_selector(move || selector.clone())
                .role(Role::ListItem)
                .aria_label(format!("{step} · {text}"))
                .flex()
                .flex_col()
                .min_w_0()
                .px_2()
                .py_1()
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(step.clone()),
                )
                .child(log_text(text))
                .when_some(offer, |row, offer| {
                    row.child(reader::offer_row(
                        Subject::Log(index),
                        &step,
                        offer,
                        &native.on_page,
                        false,
                        (locale, theme),
                    ))
                })
        }))
        .when(log.omitted > 0, |section| {
            let text = format!(
                "{} · {}",
                label(
                    locale,
                    "Additional entries omitted",
                    "Đã lược bớt mục nhật ký"
                ),
                locale.quantity(log.omitted)
            );
            section.child(
                div()
                    .id("run-log-omitted")
                    .debug_selector(|| "run-log-omitted".into())
                    .role(Role::ListItem)
                    .aria_label(text.clone())
                    .px_2()
                    .text_color(rgb(theme.muted))
                    .child(text),
            )
        })
}

/// What a Try did after a failure, without the step. A run that succeeded says
/// so too: it did not do all of its work.
pub(super) fn caught_outcome(
    ended: NativeTerminal,
    caught: &lensweft_runtime::runtime_v1::Caught,
    locale: Locale,
) -> &'static str {
    let (en, vi) = if caught.gave_up > 0 {
        (
            "The run went on after an error",
            "Lượt chạy đã đi tiếp sau lỗi",
        )
    } else if ended == NativeTerminal::Succeeded {
        ("Worked after trying again", "Đã chạy được sau khi thử lại")
    } else {
        // It ended before the next attempt could show anything.
        ("An attempt failed", "Có lần thử bị lỗi")
    };
    label(locale, en, vi)
}

fn caught_message(
    native: &NativeReport<'_>,
    caught: &lensweft_runtime::runtime_v1::Caught,
    locale: Locale,
) -> String {
    let times = locale.quantity(caught.failed);
    let mut text = format!(
        "{} · {}. ",
        caught_outcome(native.report.terminal, caught, locale),
        native.step_title(&caught.step)
    );
    text.push_str(&match locale {
        Locale::En => format!("Failed attempts: {times}."),
        Locale::Vi => format!("Số lần thử bị lỗi: {times}."),
    });
    let variable = caught.refused_variable.as_ref();
    let variable = variable.map(|id| native.output_name(id));
    for (name, refused) in [
        (label(locale, "File", "Tệp"), &caught.refused_file),
        (label(locale, "Column", "Cột"), &caught.refused_column),
        (label(locale, "Variable", "Biến"), &variable),
    ] {
        if let Some(refused) = refused {
            text.push_str(&format!(" {name}: {}.", readable(refused)));
        }
    }
    text.push(' ');
    text.push_str(&data_message(caught.failure, locale).unwrap_or_else(|| {
        diagnostic_label(locale, native_diagnostic(Some(caught.failure), false)).to_owned()
    }));
    text
}

fn native_report_details(
    native: NativeReport<'_>,
    controls: &Controls,
    locale: Locale,
    theme: Theme,
) -> Div {
    let tab = controls.section;
    let report = native.report;
    let mut details = div().flex().flex_col().min_w_0().gap_3();
    if native.stop != StopProgress::Unrequested && report.terminal == NativeTerminal::Succeeded {
        let note = label(
            locale,
            "Stop requested before display; values withheld",
            "Đã yêu cầu dừng trước khi hiển thị; giá trị được ẩn",
        );
        details = details.child(
            div()
                .id("run-results-stop-withheld")
                .role(Role::Status)
                .aria_label(note)
                .child(note),
        );
    }
    if native.log_visible
        && tab == NativeTab::Summary
        && let Some(reason) = &report.business_reason
    {
        let title = label(locale, "Business exception", "Ngoại lệ nghiệp vụ");
        let code = excerpt(&reason.code, false);
        let message = excerpt(reason.message.as_deref().unwrap_or_default(), false);
        let spoken = if message.is_empty() {
            format!("{title} · {code}")
        } else {
            format!("{title} · {code} · {message}")
        };
        details = details.child(
            div()
                .id("run-results-business-reason")
                .debug_selector(|| "run-results-business-reason".into())
                .role(Role::Status)
                .aria_label(spoken)
                .flex()
                .flex_col()
                .min_w_0()
                .child(run_rows::heading(theme, title, None))
                .child(log_text(code))
                .when(!message.is_empty(), |section| {
                    section.child(log_text(message))
                }),
        );
    }
    let remediation = match report.terminal {
        NativeTerminal::Rejected(Failure::InvalidBinding | Failure::MissingValue) => Some(label(
            locale,
            "Check typed inputs and make sure each source is available before this step.",
            "Kiểm tra kiểu đầu vào và bảo đảm từng nguồn có trước bước này.",
        )),
        NativeTerminal::Rejected(Failure::EmptyPattern)
        | NativeTerminal::Failed(Failure::EmptyPattern) => Some(label(
            locale,
            "The text to look for is empty. Set a non-empty Find value in Replace, or a non-empty value in the rule of a Filter or an If.",
            "Đoạn chữ cần tìm đang trống. Hãy nhập giá trị Tìm không trống cho Replace, hoặc giá trị không trống cho quy tắc của Filter hay If.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("duration")) => Some(label(
            locale,
            "Use a whole number of milliseconds from 0 to 86,400,000 for Wait.",
            "Nhập số mili giây nguyên từ 0 đến 86.400.000 cho bước Chờ.",
        )),
        NativeTerminal::Rejected(Failure::WaitsTooLong) => Some(label(
            locale,
            "The waits in this workflow add up to 24 hours or more, and one run lasts at most 24 hours. Shorten or remove a Wait step.",
            "Các bước Chờ trong quy trình cộng lại từ 24 giờ trở lên, mà một lượt chạy kéo dài tối đa 24 giờ. Hãy rút ngắn hoặc xoá một bước Chờ.",
        )),
        NativeTerminal::Rejected(Failure::NoDate) => Some(label(
            locale,
            "Studio could not find out today's date here. Check the date, time and time zone in the settings of Windows, then run again.",
            "Studio không xác định được ngày hôm nay trên máy này. Hãy kiểm tra ngày giờ và múi giờ trong cài đặt Windows rồi chạy lại.",
        )),
        NativeTerminal::Rejected(Failure::NoPerson) => Some(label(
            locale,
            "This version of Studio cannot show a question while a workflow runs yet. Remove this step to run the workflow.",
            "Phiên bản Studio này chưa hiện được câu hỏi trong lúc chạy. Hãy bỏ bước này để chạy quy trình.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("timezone")) => Some(label(
            locale,
            "Clear Timezone in the rejected step. This run cannot apply a timezone.",
            "Xoá Timezone ở bước bị từ chối. Lượt chạy này chưa áp dụng được múi giờ.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("locale")) => Some(label(
            locale,
            "Clear Locale in the rejected step. This run cannot apply a locale.",
            "Xoá Locale ở bước bị từ chối. Lượt chạy này chưa áp dụng được locale.",
        )),
        NativeTerminal::Rejected(Failure::Limit) | NativeTerminal::Failed(Failure::Limit) => {
            Some(label(
                locale,
                "Reduce the workflow size or the amount of data supplied to this run. A text step takes at most 8,192 bytes, and all values outside tables and files together 65,536.",
                "Giảm kích thước quy trình hoặc lượng dữ liệu đưa vào lượt chạy này. Một bước văn bản nhận tối đa 8.192 byte; mọi giá trị ngoài bảng và tệp cộng lại tối đa 65.536 byte.",
            ))
        }
        _ => None,
    };
    let remediation = remediation
        .map(str::to_owned)
        .or_else(|| match report.terminal {
            NativeTerminal::Rejected(failure) | NativeTerminal::Failed(failure) => {
                data_message(failure, locale)
            }
            _ => None,
        });
    if report.terminal == NativeTerminal::Rejected(Failure::UnsupportedAction) {
        let message = supported_actions(locale);
        details = details.child(
            div()
                .id("run-results-remediation")
                .debug_selector(|| "run-results-supported-actions".into())
                .role(Role::Status)
                .aria_label(message.clone())
                .whitespace_normal()
                .child(message),
        );
    } else if let Some(remediation) = remediation {
        details = details.child(
            div()
                .id("run-results-remediation")
                .debug_selector(|| "run-results-remediation".into())
                .role(Role::Status)
                .aria_label(remediation.clone())
                .whitespace_normal()
                .child(remediation),
        );
    }

    if let Some(text) = &native.loop_failure {
        details = details.child(
            div()
                .id("run-results-loop-failure")
                .debug_selector(|| "run-results-loop-failure".into())
                .role(Role::Status)
                .aria_label(text.clone())
                .whitespace_normal()
                .child(text.clone()),
        );
    } else if let Some(node) = &report.rejected_node {
        details = details.child(format!(
            "{}: {}",
            if matches!(report.terminal, NativeTerminal::Rejected(_)) {
                label(locale, "Rejected step", "Bước bị từ chối")
            } else {
                label(locale, "Stopped at step", "Dừng ở bước")
            },
            node.as_str()
        ));
    }
    let refused_variable = report.refused_variable.as_ref();
    let refused_variable = refused_variable.map(|id| native.output_name(id));
    for (key, name, refused) in [
        (
            "run-results-refused-file",
            label(locale, "File", "Tệp"),
            &report.refused_file,
        ),
        (
            "run-results-refused-column",
            label(locale, "Column", "Cột"),
            &report.refused_column,
        ),
        (
            "run-results-refused-variable",
            label(locale, "Variable", "Biến"),
            &refused_variable,
        ),
    ] {
        let Some(refused) = refused else { continue };
        let text = format!("{name}: {}", readable(refused));
        details = details.child(
            div()
                .id(key)
                .debug_selector(move || key.into())
                .role(Role::Label)
                .aria_label(text.clone())
                .whitespace_normal()
                .child(text),
        );
    }
    for (index, caught) in report.caught.iter().enumerate() {
        let text = caught_message(&native, caught, locale);
        details = details.child(
            div()
                .id(("run-results-caught", index))
                .debug_selector(move || format!("run-results-caught-{index}"))
                .role(Role::Status)
                .aria_label(text.clone())
                .whitespace_normal()
                .child(text),
        );
    }
    let mut outputs = div()
        .id("run-results-native-outputs")
        .debug_selector(|| "run-results-native-outputs".into())
        .role(Role::List)
        .aria_label(label(locale, "Workflow outputs", "Đầu ra quy trình"))
        .flex()
        .flex_col()
        .min_w_0()
        .child(run_rows::heading(
            theme,
            label(locale, "Outputs", "Đầu ra"),
            None,
        ));
    if report.terminal == NativeTerminal::Succeeded && !report.outputs.is_empty() {
        let reveal = native.outputs_visible && native.stop == StopProgress::Unrequested;
        for (index, (id, value)) in report.outputs.iter().enumerate() {
            let kind = output_type(value);
            let state = if reveal {
                (label(locale, "Available", "Có sẵn"), theme.success)
            } else {
                (label(locale, "Withheld", "Đã ẩn"), theme.muted)
            };
            let offer = controls.offer(Subject::Output(index)).filter(|_| reveal);
            let mut size = None;
            let value_id = ("run-results-native-value", index);
            let shown = match value {
                _ if !reveal => div()
                    .text_color(rgb(theme.muted))
                    .child(label(locale, "Value withheld", "Đã ẩn giá trị"))
                    .into_any_element(),
                Value::Text(text) => {
                    let preview = crate::value_preview::preview_text(text, TEXT_CHARACTER_LIMIT);
                    // Summary shares the dock with the step list, so the exact
                    // size stays in Values where the row has the full width.
                    size = (tab == NativeTab::Values).then(|| {
                        byte_size(
                            ("run-results-native-value-bytes", index),
                            preview.bytes,
                            locale,
                            theme,
                        )
                    });
                    value_text(value_id, &preview, locale)
                }
                Value::Table(table) => {
                    let text = reader::table::summary(table, locale);
                    div()
                        .id(value_id)
                        .role(Role::Label)
                        .aria_label(text.clone())
                        .whitespace_normal()
                        .child(text)
                        .into_any_element()
                }
                value => {
                    let text = match value {
                        Value::Boolean(true) => label(locale, "True", "Đúng").to_owned(),
                        Value::Boolean(false) => label(locale, "False", "Sai").to_owned(),
                        Value::Integer(n) => n.to_string(),
                        Value::Date(date) => date.to_string(),
                        value => reader::structured(value).expect("structured value"),
                    };
                    // A long value shows its start here and opens in the reader.
                    let shown = if offer.is_some() {
                        let start: String = text.chars().take(TEXT_CHARACTER_LIMIT).collect();
                        format!(
                            "{}…",
                            start
                                .lines()
                                .map(str::trim_start)
                                .collect::<Vec<_>>()
                                .join(" ")
                        )
                    } else {
                        text
                    };
                    let visible = reader::readable(&shown, true);
                    div()
                        .id(value_id)
                        .role(Role::Label)
                        .aria_label(visible.clone())
                        .whitespace_normal()
                        .child(visible)
                        .into_any_element()
                }
            };
            let name = native.output_name(id);
            outputs = outputs
                .child(
                    run_rows::ValueRow {
                        selector: format!("run-results-output-{}", id.as_str()),
                        caption: name.clone(),
                        id: id.as_str().to_owned(),
                        kind,
                        value: shown,
                        size,
                        state,
                    }
                    .view(theme, ("run-results-native-output-row", index)),
                )
                .when_some(offer, |group, offer| {
                    group.child(reader::offer_row(
                        Subject::Output(index),
                        &name,
                        offer,
                        &native.on_page,
                        matches!(value, Value::Table(_)),
                        (locale, theme),
                    ))
                });
        }
    } else {
        outputs = outputs.child(div().px_2().text_color(rgb(theme.muted)).child(label(
            locale,
            "No results",
            "Không có kết quả",
        )));
    }
    let full_trace = tab == NativeTab::Debugger;
    let text = if full_trace {
        format!(
            "{} · {}",
            label(locale, "What each step did", "Diễn biến từng bước"),
            locale.quantity(report.events.len())
        )
    } else {
        label(
            locale,
            "Recent steps in order",
            "Các bước gần đây theo thứ tự",
        )
        .to_owned()
    };
    let mut history = div()
        .id("run-results-native-history")
        .debug_selector(|| "run-results-native-history".into())
        .role(Role::List)
        .aria_label(text.clone())
        .flex()
        .flex_col()
        .min_w_0()
        .child(run_rows::heading(
            theme,
            text,
            full_trace.then(|| {
                label(
                    locale,
                    "without values or timing",
                    "không có giá trị hay thời gian",
                )
            }),
        ));
    if report.events.is_empty() {
        history = history.child(label(
            locale,
            "No step events reported",
            "Chưa ghi nhận sự kiện bước",
        ));
    }
    // Loops can report thousands of events. Debugger pages through the full
    // accepted terminal trace; History keeps a compact recent excerpt.
    let total = report.events.len();
    let shown = if full_trace {
        reader::trace_range(controls, total)
    } else {
        total.saturating_sub(HISTORY_LIMIT)..total
    };
    if full_trace {
        history = history.children(reader::trace_pager(
            total,
            controls,
            &native.on_page,
            locale,
            theme,
        ));
    }
    for (index, event) in report
        .events
        .iter()
        .enumerate()
        .take(shown.end)
        .skip(shown.start)
    {
        let phase = phase_label(event.phase, locale);
        let title = native.step_title(&event.node);
        let detail = format!(
            "{} · {title} · {} · {phase}",
            locale.quantity(index + 1),
            event.node.as_str()
        );
        let selector = format!("run-trace-event-{}", index + 1);
        history = history.child(
            run_rows::row(("run-results-native-history-row", index), selector, detail)
                .child(
                    div()
                        .flex_none()
                        .w(px(24.))
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(locale.quantity(index + 1)),
                )
                .child(div().flex_1().min_w_0().truncate().child(title))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(if event.phase == Phase::Completed {
                            theme.success
                        } else {
                            theme.muted
                        }))
                        .child(phase.to_owned()),
                ),
        );
    }
    let visible_log = (native.log_visible
        && matches!(tab, NativeTab::Summary | NativeTab::Debugger)
        && !report.log.entries.is_empty())
    .then(|| native_log(&native, controls, locale, theme));
    match tab {
        // Summary shows exact step states beside published outputs; the
        // current observed event trace remains in Debugger and History.
        NativeTab::Summary => details.child(outputs).children(visible_log),
        NativeTab::Values => details
            .child(render_sent_inputs(
                native.sent_inputs,
                native.inputs_visible,
                locale,
                theme,
            ))
            .child(outputs)
            .child(
                div()
                    .id("run-results-locals-disclosure")
                    .debug_selector(|| "run-results-locals-disclosure".into())
                    .role(Role::Group)
                    .aria_label(label(
                        locale,
                        "Local variables · not shown",
                        "Biến cục bộ · không hiện",
                    ))
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(run_rows::heading(
                        theme,
                        label(locale, "Locals", "Biến cục bộ"),
                        Some(label(locale, "not published", "không công bố")),
                    ))
                    .child(
                        run_rows::note(
                            theme,
                            label(
                                locale,
                                "Local values stay inside the run and are not shown.",
                                "Giá trị cục bộ ở lại trong lượt chạy và không hiện ra.",
                            ),
                        )
                        .px_2(),
                    ),
            ),
        NativeTab::Debugger => details
            .child(unavailable_debugger_controls(locale, theme))
            .children(visible_log)
            .child(history),
        NativeTab::History => details
            .child(RunHistory::to_view(native.history, locale, theme))
            .child(run_rows::note(
                theme,
                label(
                    locale,
                    "The steps below are from the current run only.",
                    "Các bước bên dưới chỉ thuộc lượt chạy hiện tại.",
                ),
            ))
            .child(history),
    }
}

#[cfg(test)]
pub(super) fn render(
    selected: Option<RunIdentity>,
    source: Source<'_>,
    controls: &Controls,
    locale: Locale,
    theme: Theme,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    render_impl(
        selected,
        source,
        controls,
        (locale, theme),
        None,
        None,
        on_back,
    )
}

fn render_impl(
    selected: Option<RunIdentity>,
    source: Source<'_>,
    controls: &Controls,
    (locale, theme): (Locale, Theme),
    native: Option<NativeReport<'_>>,
    chrome: Option<NativeDockChrome>,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let dock = native.is_some();
    // Every tab of an uncomplicated success leads with its own content; the
    // passive preflight receipt follows. Other terminals keep it first.
    let concise_success = native
        .as_ref()
        .is_some_and(|native| native_summary_outer_slot(native.report, native.stop) == 0);
    let inline_back = native.as_ref().is_some_and(|native| native.inline_back);
    let (tabs, summary, summary_focus, wide_summary) =
        chrome.map_or((None, None, Vec::new(), false), |chrome| {
            (
                Some(chrome.tabs),
                chrome.summary,
                chrome.summary_focus,
                chrome.wide_summary,
            )
        });
    let projection = Projection::current(selected, source);
    #[cfg(test)]
    let fixture = projection.availability == Availability::Fixture;
    #[cfg(not(test))]
    let fixture = false;
    let title = label(locale, "Run results", "Kết quả lượt chạy");
    let back_label = if dock {
        // Existing native Back is the explicit retirement boundary for the
        // current raw report before ordinary authoring becomes available.
        label(locale, "Return to editing", "Quay lại chỉnh sửa")
    } else {
        label(locale, "Back", "Quay lại")
    };
    let reading = controls.reading.clone();
    let back = controls.back.clone();
    let scroll = controls.scroll.clone();
    let back_callback = Rc::new(on_back);
    let escape_callback = back_callback.clone();
    let key_back = back_callback.clone();
    let on_page = native.as_ref().map(|native| native.on_page.clone());
    let arrows = native
        .as_ref()
        .map_or([None, None], |native| controls.arrow_steps(native.report));
    let (tabs, reader_page) = match native
        .as_ref()
        .and_then(|native| reader::view(native, controls, locale, theme))
    {
        Some((bar, page)) => (Some(bar), Some(page)),
        None => (tabs, None),
    };
    let reader_open = reader_page.is_some();
    let export_bar = native.as_ref().and_then(|native| {
        let toolbar = native.export.as_ref()?;
        reader_open
            .then(|| toolbar.view(&controls.export_save, &controls.export_copy, locale, theme))
    });
    let key_page = on_page.clone();
    let mut list = div()
        .id(stable_element("run-results-reading", &reading, selected))
        .debug_selector(|| "run-results-reading".into())
        .track_focus(&reading)
        .track_scroll(&scroll)
        .focus_visible(move |el| theme.focus_ring(el))
        .aria_label(title)
        .aria_keyshortcuts(if arrows == [None, None] {
            "PageUp PageDown Home End"
        } else {
            "PageUp PageDown Home End Left Right"
        })
        .overflow_hidden()
        .overflow_y_scroll()
        .min_h_0()
        .min_w_0()
        .when(dock, |list| list.flex_1())
        .flex()
        .flex_col()
        .gap_3()
        .px_3()
        .py_2()
        .on_key_down(move |event, w, c| {
            if reading.is_focused(w)
                && let Some(turn) = &key_page
                && let Some(step) = reader::arrow(arrows, event)
            {
                turn(step, &reading, w, c);
                w.prevent_default();
                c.stop_propagation();
            } else if reading.is_focused(w)
                && !event.prefer_character_input
                && event.keystroke.modifiers == Default::default()
                && scroll_reading(&scroll, &event.keystroke.key, w)
            {
                w.prevent_default();
                c.stop_propagation();
            }
        });
    if let Some(page) = reader_page {
        list = list.child(page);
    } else if let Some(report) = projection.report {
        let (intermediate, final_value) = report.displayable_text();
        let preflight = match report.gate {
            Gate::Unreported => label(locale, "Checks not reported", "Không có báo cáo kiểm tra"),
            Gate::Ready => label(locale, "Passed the checks", "Đã qua kiểm tra"),
            Gate::Refused => label(locale, "Cannot run yet", "Chưa chạy được"),
        };
        list = list
            .when(!dock, |list| {
                list.child(
                    div()
                        .id("run-results-status")
                        .debug_selector(|| "run-results-status".into())
                        .role(Role::Status)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(status_label(locale, &report)),
                )
            })
            .when(!concise_success, |list| list.child(div().child(preflight)))
            .when(
                report.status.connection == Connection::Disconnected
                    && report.status.terminal.is_some(),
                |list| {
                    list.child(div().text_color(rgb(theme.muted)).child(label(
                        locale,
                        "Connection lost; showing the last known status",
                        "Mất kết nối; đang hiện trạng thái gần nhất",
                    )))
                },
            )
            .when(
                native.is_none()
                    && report.status.stop != StopProgress::Unrequested
                    && report.status.terminal.is_none(),
                |list| {
                    let stop = match report.status.stop {
                        StopProgress::Accepted => label(
                            locale,
                            "Stopping; the run has not ended yet",
                            "Đang dừng; lượt chạy chưa kết thúc",
                        ),
                        _ => label(
                            locale,
                            "Stop requested; the run has not ended yet",
                            "Đã yêu cầu dừng; lượt chạy chưa kết thúc",
                        ),
                    };
                    list.child(
                        div()
                            .id("run-results-stop-status")
                            .role(Role::Status)
                            .child(stop),
                    )
                },
            )
            .when(!concise_success, |list| {
                list.child(
                    div()
                        .id("run-results-diagnostic")
                        .debug_selector(|| "run-results-diagnostic".into())
                        .child(diagnostic_label(locale, report.diagnostic)),
                )
            })
            .when(native.is_none(), |list| {
                list.child(div().id("run-results-output").child(output_label(
                    locale,
                    report.output,
                    final_value.is_some(),
                )))
                .when_some(intermediate, |list, value| {
                    list.child(text_card(
                        "run-results-intermediate-text",
                        label(locale, "Intermediate Text", "Văn bản trung gian"),
                        value,
                        locale,
                        theme,
                    ))
                })
                .when_some(final_value, |list, value| {
                    list.child(text_card(
                        "run-results-final-text",
                        label(locale, "Final Text", "Văn bản cuối"),
                        value,
                        locale,
                        theme,
                    ))
                })
                .child(
                    div()
                        .id("run-results-history")
                        .role(Role::List)
                        .aria_label(label(
                            locale,
                            "Recent events for this attempt",
                            "Sự kiện gần đây của lần chạy này",
                        ))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .border_t_1()
                        .border_color(rgb(theme.border))
                        .pt_2()
                        .when(projection.history.is_empty(), |rows| {
                            rows.child(div().child(label(
                                locale,
                                "No matching history reported",
                                "Chưa ghi nhận lịch sử phù hợp",
                            )))
                        })
                        .children(projection.history.into_iter().enumerate().map(
                            |(index, milestone)| {
                                div()
                                    .id(("run-results-history-row", index))
                                    .role(Role::ListItem)
                                    .child(milestone_label(locale, milestone))
                            },
                        )),
                )
            })
            .when_some(native, |list, native| {
                let details = native_report_details(native, controls, locale, theme);
                if let Some(summary) = summary {
                    // Exactly one responsive group in the outer reading scroll.
                    // Existing focus-driven scroll reveal addresses this same
                    // direct child, independent of row/column arrangement.
                    let column = || div().min_w_0().when(wide_summary, |col| col.flex_1());
                    list.child(
                        div()
                            .id("run-summary-layout")
                            .debug_selector(|| "run-summary-layout".into())
                            .role(Role::Group)
                            .aria_label(label(
                                locale,
                                "Step states and outputs",
                                "Trạng thái bước và đầu ra",
                            ))
                            .flex()
                            .min_w_0()
                            .gap(px(if wide_summary { 20. } else { 12. }))
                            .when(!wide_summary, |group| group.flex_col())
                            .child(column().child(summary))
                            .child(column().child(details)),
                    )
                } else {
                    list.child(details)
                }
            })
            .when(concise_success, |list| {
                // These exact receipt facts are still readable. They are
                // passive, not redundant above the authored state rows, and
                // never replace a real failure, refusal or Stop diagnostic.
                let receipt = format!(
                    "{} · {}",
                    preflight,
                    diagnostic_label(locale, report.diagnostic)
                );
                list.child(
                    div()
                        .id("run-results-success-receipt")
                        .debug_selector(|| "run-results-success-receipt".into())
                        .role(Role::Label)
                        .aria_label(receipt.clone())
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(receipt),
                )
            });
    } else {
        let message = match projection.availability {
            Availability::SelectionChanged => label(
                locale,
                "Selection changed; no result shown",
                "Đã đổi lựa chọn; không hiển thị kết quả",
            ),
            _ => label(locale, "No run to show", "Chưa có lượt chạy để hiện"),
        };
        list = list.child(
            div()
                .id("run-results-unavailable")
                .role(Role::Status)
                .child(message),
        );
    }
    let back_button = button(theme, stable_element("run-results-back", &back, selected))
        .debug_selector(|| "run-results-back".into())
        .track_focus(&back)
        .key_context("ActivateChoice")
        .on_action(move |_: &super::ActivateChoice, w, c| {
            if w.is_window_active() {
                key_back(w, c);
            }
        })
        .aria_label(back_label)
        .px_2()
        .when(dock, |control| control.text_color(rgb(theme.accent)))
        .child(back_label)
        .on_click(move |_, w, c| {
            if w.is_window_active() {
                back_callback(w, c);
            }
        });
    let (inline, footer) = if inline_back {
        (Some(back_button), None)
    } else {
        (
            None,
            Some(
                crate::ui::dialog::footer()
                    .when(dock, |footer| footer.px_2())
                    .when(!dock, |footer| footer.p_3())
                    .child(back_button),
            ),
        )
    };
    let escape_reading = controls.reading.clone();
    let escape_back = controls.back.clone();
    let escape_tabs = controls.sections.clone();
    let escape_reader: Vec<_> = if reader_open {
        controls.reader_order()
    } else {
        controls.placed().into_iter().map(|at| at.focus).collect()
    };
    let surface = if dock {
        // The native report is a real child of the Run dock. The fixture
        // renderer retains its original modal shell and acceptance path.
        div()
            .id("runtime-run-results")
            .debug_selector(|| "runtime-run-results".into())
            .role(Role::Group)
            .aria_label(title)
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(theme.workspace))
            .rounded_b(px(metrics::CARD_RADIUS))
    } else {
        dialog_shell("runtime-run-results", title, theme)
    };
    surface
        .key_context("RuntimeRunResults")
        .on_action(move |_: &super::Dismiss, w, c| {
            // One level at a time: the reader first, then the report.
            if reader_open
                && let Some(turn) = &on_page
                && let Some(focus) = escape_reader
                    .iter()
                    .chain([&escape_back])
                    .find(|focus| focus.is_focused(w))
            {
                turn(PageStep::Close, focus, w, c);
            } else if w.is_window_active()
                && (escape_reading.is_focused(w)
                    || escape_back.is_focused(w)
                    || (dock
                        && (escape_tabs.iter().any(|tab| tab.is_focused(w))
                            || escape_reader.iter().any(|item| item.is_focused(w))
                            || summary_focus.iter().any(|row| row.is_focused(w)))))
            {
                escape_callback(w, c);
            } else {
                c.propagate();
            }
        })
        .when(!dock, |surface| {
            surface.child(
                div()
                    .flex_none()
                    .p_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
        })
        .when_some(tabs, |surface, tabs| {
            surface.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .min_w_0()
                    .gap_2()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(tabs.flex_1())
                    .children(inline),
            )
        })
        .when(fixture, |surface| {
            surface.child(
                div()
                    .id("run-results-fixture")
                    .debug_selector(|| "run-results-fixture".into())
                    .role(Role::Status)
                    .flex_none()
                    .px_3()
                    .child(label(
                        locale,
                        "UI fixture only; no run was started",
                        "Chỉ là dữ liệu thử giao diện; không có lượt chạy",
                    )),
            )
        })
        .children(export_bar)
        .child(list)
        .children(footer)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_refused_failed_or_timed_out_run_is_a_problem() {
        use super::{Failure, Locale, NativeTerminal as End};
        let problem = |terminal, locale| {
            super::native_problem(
                &super::RunReport {
                    workflow_id: lensweft_editor::Id::new("run").unwrap(),
                    revision: 1,
                    generation: 1,
                    terminal,
                    rejected_node: None,
                    refused_file: None,
                    refused_column: None,
                    refused_variable: None,
                    events: vec![],
                    log: Default::default(),
                    business_reason: None,
                    caught: Vec::new(),
                    cells: Vec::new(),
                    tables: Vec::new(),
                    first_rows: Default::default(),
                    outputs: vec![],
                },
                locale,
            )
        };
        for locale in [Locale::En, Locale::Vi] {
            for quiet in [End::Succeeded, End::Stopped, End::Cancelled] {
                assert_eq!(problem(quiet, locale), None);
            }
            assert!(problem(End::Failed(Failure::MissingValue), locale).is_some());
            assert!(problem(End::Rejected(Failure::StaleRevision), locale).is_some());
        }
        assert_eq!(
            problem(End::TimedOut, Locale::En),
            Some("The run reached its time limit.")
        );
    }

    #[test]
    fn observed_terminal_archive_is_bounded_exact_and_session_local() {
        let session = std::rc::Rc::new(());
        let other = std::rc::Rc::new(());
        let mut archive = None;
        for generation in 1..=10 {
            super::RunHistory::record_metadata(
                &mut archive,
                &session,
                super::AttemptMetadata {
                    generation,
                    revision: generation + 5,
                    terminal: super::NativeTerminal::Succeeded,
                    passed_errors: false,
                    stop_requested: false,
                },
            );
        }
        let current = super::RunHistory::current(&archive, &session).unwrap();
        assert_eq!(
            current
                .entries
                .iter()
                .map(|entry| entry.generation)
                .collect::<Vec<_>>(),
            vec![10, 9, 8, 7, 6, 5, 4, 3]
        );
        assert!(super::RunHistory::current(&archive, &other).is_none());
        super::RunHistory::record_metadata(
            &mut archive,
            &session,
            super::AttemptMetadata {
                generation: 10,
                revision: 99,
                terminal: super::NativeTerminal::Cancelled,
                passed_errors: false,
                stop_requested: true,
            },
        );
        assert_eq!(
            super::RunHistory::current(&archive, &session)
                .unwrap()
                .entries[0]
                .revision,
            15
        );
        super::RunHistory::record_metadata(
            &mut archive,
            &other,
            super::AttemptMetadata {
                generation: 11,
                revision: 0,
                terminal: super::NativeTerminal::Stopped,
                passed_errors: false,
                stop_requested: true,
            },
        );
        assert!(super::RunHistory::current(&archive, &session).is_none());
        let entries = &super::RunHistory::current(&archive, &other)
            .unwrap()
            .entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].generation, 11);
        assert_eq!(entries[0].terminal, super::NativeTerminal::Stopped);
    }

    use super::*;
    use lensweft_runtime::run_control::{Evidence, Terminal};
    use std::num::NonZeroU64;

    fn identity(run: u64, attempt: u64, revision: u8) -> RunIdentity {
        RunIdentity {
            run: NonZeroU64::new(run).unwrap(),
            attempt: NonZeroU64::new(attempt).unwrap(),
            revision: [revision; 32],
        }
    }

    fn completed(id: RunIdentity, recent: &[HistoryRow]) -> Report<'_> {
        Report {
            status: Status {
                identity: id,
                connection: Connection::Connected,
                stop: StopProgress::Unrequested,
                terminal: Some(Terminal {
                    kind: TerminalKind::Completed,
                    evidence: Evidence::Adapter,
                }),
            },
            gate: Gate::Ready,
            progress: Progress::Unreported,
            diagnostic: Diagnostic::Protected,
            output: Output::BoundText,
            inspection: None,
            recent,
        }
    }

    #[test]
    fn bound_text_is_not_inspection_permission_and_retired_snapshots_are_withheld() {
        let selected = identity(4, 2, 9);
        let mut receipt = completed(selected, &[]);
        assert_eq!(receipt.displayable_text(), (None, None));
        for foreign in [identity(3, 2, 9), identity(4, 1, 9), identity(4, 2, 8)] {
            receipt.inspection = Some(InspectionText {
                identity: foreign,
                intermediate: Some("not this run"),
                final_value: Some("not this result"),
            });
            assert_eq!(receipt.displayable_text(), (None, None));
        }
        receipt.inspection = Some(InspectionText {
            identity: selected,
            intermediate: Some("draft-independent intermediate"),
            final_value: Some("actual output"),
        });
        assert_eq!(
            receipt.displayable_text(),
            (
                Some("draft-independent intermediate"),
                Some("actual output")
            )
        );
        receipt.status.terminal = None;
        receipt.progress = Progress::Running;
        assert_eq!(
            receipt.displayable_text(),
            (Some("draft-independent intermediate"), None)
        );
        receipt.status.stop = StopProgress::Accepted;
        receipt.status.connection = Connection::Disconnected;
        assert_eq!(receipt.displayable_text(), (None, None));
        let status = status_label(Locale::En, &receipt);
        assert_eq!(status, "Connection lost; the result is not known");
    }

    #[test]
    fn exact_run_filters_history_and_bounds_display() {
        let selected = identity(5, 1, 10);
        let mut recent = vec![HistoryRow {
            identity: identity(5, 2, 10),
            milestone: Milestone::Running,
        }];
        recent.extend(
            [HistoryRow {
                identity: selected,
                milestone: Milestone::Terminal(TerminalKind::Completed),
            }; 25],
        );
        let mismatched = Projection::current(
            Some(identity(5, 1, 11)),
            Source::Report(completed(selected, &recent)),
        );
        assert_eq!(mismatched.availability, Availability::SelectionChanged);
        assert!(mismatched.history.is_empty() && mismatched.report.is_none());
        let projection =
            Projection::current(Some(selected), Source::Report(completed(selected, &recent)));
        assert_eq!(
            projection.history,
            [Milestone::Terminal(TerminalKind::Completed); HISTORY_LIMIT]
        );
        assert_eq!(bounded_text("Xin chào"), ("Xin chào".to_owned(), false));
        assert_eq!(
            bounded_text("x\n\u{202e}y"),
            ("x\\u{a}\\u{202e}y".to_owned(), false)
        );
        let long = "ắ".repeat(TEXT_CHARACTER_LIMIT + 1);
        assert_eq!(
            bounded_text(&long),
            ("ắ".repeat(TEXT_CHARACTER_LIMIT), true)
        );
    }

    #[cfg(all(target_os = "linux", debug_assertions))]
    mod native {
        use super::*;
        use gpui::{AnyElement, Context, TestAppContext, VisualTestContext, size};

        struct Fixture {
            controls: Controls,
            previous: FocusHandle,
            showing: bool,
            stale: bool,
            locale: Locale,
        }

        impl Render for Fixture {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let theme = if self.locale == Locale::En {
                    Theme::LIGHT
                } else {
                    Theme::DARK
                };
                let contents: AnyElement = if self.showing {
                    let owner = identity(11, 1, 2);
                    let events = [HistoryRow {
                        identity: owner,
                        milestone: Milestone::Terminal(TerminalKind::Completed),
                    }; HISTORY_LIMIT];
                    let mut report = completed(owner, &events);
                    report.inspection = Some(InspectionText {
                        identity: owner,
                        intermediate: Some("FDA"),
                        final_value: Some("FDA-02"),
                    });
                    let weak = cx.weak_entity();
                    render(
                        Some(if self.stale {
                            identity(11, 2, 2)
                        } else {
                            owner
                        }),
                        Source::Fixture(report),
                        &self.controls,
                        self.locale,
                        theme,
                        move |w, c| {
                            let _ = weak.update(c, |state, cx| {
                                state.showing = false;
                                w.focus(&state.previous, cx);
                                cx.notify();
                            });
                        },
                    )
                    .into_any_element()
                } else {
                    button(theme, "results-fixture-caller")
                        .track_focus(&self.previous)
                        .child("Fixture caller")
                        .into_any_element()
                };
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .text_color(rgb(theme.ink))
                    .child(contents)
            }
        }

        fn draw(test: &mut VisualTestContext) {
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
        }

        #[gpui::test]
        fn run_results_fixture_displays_exact_bounded_text_and_retires_it_before_back(
            cx: &mut TestAppContext,
        ) {
            cx.update(crate::ui::init_studio_kit);
            for (locale, width, height) in [(Locale::En, 1024., 768.), (Locale::Vi, 352., 320.)] {
                let (fixture, test) = cx.add_window_view(|w, c| {
                    let controls = Controls::new(c);
                    w.focus(&controls.reading, c);
                    Fixture {
                        controls,
                        previous: c.focus_handle().tab_stop(true),
                        showing: true,
                        stale: false,
                        locale,
                    }
                });
                test.simulate_resize(size(px(width), px(height)));
                test.simulate_accessibility_activation();
                fixture.update_in(test, |_, w, _| w.activate_window());
                draw(test);
                let sheet = test.debug_bounds("runtime-run-results").unwrap();
                assert!(sheet.right() <= px(width));
                let started = test.debug_bounds("run-results-status").unwrap();
                assert!(sheet.contains(&started.center()));
                assert!(test.debug_bounds("run-results-fixture").is_some());
                if locale == Locale::En {
                    assert!(test.debug_bounds("run-results-intermediate-text").is_some());
                    assert!(test.debug_bounds("run-results-final-text").is_some());
                } else {
                    test.simulate_keystrokes("pagedown");
                    draw(test);
                    fixture.read_with(test, |state, _| {
                        assert!(state.controls.scroll.offset().y < px(0.))
                    });
                }
                fixture.update_in(test, |state, _, c| {
                    state.stale = true;
                    c.notify();
                });
                draw(test);
                assert!(test.debug_bounds("run-results-intermediate-text").is_none());
                assert!(test.debug_bounds("run-results-final-text").is_none());
                let back = test.debug_bounds("run-results-back").unwrap();
                assert!(sheet.contains(&back.center()));
                test.simulate_click(back.center(), Default::default());
                draw(test);
                test.update(|w, c| {
                    let state = fixture.read(c);
                    assert!(!state.showing && state.previous.is_focused(w));
                });
            }
        }
    }
}
