//! Private Studio Runtime V1 Results presentation, not the Runtime bridge.
//!
//! The future host owns the selected run, observation and inspection lifetimes.
//! It must lend the already-authorized, current snapshot for each render and
//! withdraw it on replacement or revocation. This surface never starts,
//! cancels, polls, persists or copies anything. Draft Test is a separate view.
use super::{button, settings::dialog_shell};
use crate::{
    catalog::{Locale, Msg},
    style::{Theme, metrics},
};
use gpui::{
    App, Div, ElementId, FocusHandle, FontWeight, Pixels, Role, ScrollHandle, Stateful, Window,
    div, point, prelude::*, px, rgb,
};
use lensweft_runtime::run_control::{Connection, RunIdentity, Status, StopProgress, TerminalKind};
use lensweft_runtime::runtime_v1::{Failure, Phase, RunReport, Terminal as NativeTerminal, Value};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

const HISTORY_LIMIT: usize = 8;
const HISTORY_INPUT_LIMIT: usize = 24;
const TEXT_CHARACTER_LIMIT: usize = 160;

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
        TerminalKind::ObservedStop => label(locale, "Stop observed", "Đã ghi nhận dừng"),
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
                "Run evidence inconsistent; outcome withheld",
                "Bằng chứng không nhất quán; đã ẩn kết quả",
            );
        }
        return terminal_label(locale, terminal.kind);
    }
    match (report.status.connection, report.progress, report.gate) {
        (Connection::Disconnected, _, _) => label(
            locale,
            "Disconnected; final outcome unreported",
            "Mất kết nối; chưa có kết quả cuối",
        ),
        (_, _, Gate::Refused) => label(locale, "Preflight refused", "Kiểm tra trước chạy từ chối"),
        #[cfg(test)]
        (_, Progress::Running, Gate::Ready) => label(locale, "Running", "Đang chạy"),
        (_, _, Gate::Ready) => label(
            locale,
            "Preflight ready; run start unreported",
            "Đã kiểm tra; chưa ghi nhận bắt đầu chạy",
        ),
        _ => label(
            locale,
            "Run progress unreported",
            "Chưa ghi nhận tiến độ chạy",
        ),
    }
}

fn diagnostic_label(locale: Locale, diagnostic: Diagnostic) -> &'static str {
    match diagnostic {
        Diagnostic::NoReport => label(locale, "No diagnostic reported", "Chưa ghi nhận chẩn đoán"),
        Diagnostic::Protected => label(
            locale,
            "Diagnostic details withheld",
            "Đã ẩn chi tiết chẩn đoán",
        ),
        Diagnostic::PreflightRefused => label(
            locale,
            "The run did not pass preflight",
            "Lượt chạy không qua kiểm tra trước",
        ),
        Diagnostic::UnsupportedAction => label(
            locale,
            "An action is outside the admitted scope",
            "Một thao tác nằm ngoài phạm vi cho phép",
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
        Milestone::Running => label(locale, "Run observed", "Đã ghi nhận lượt chạy"),
        #[cfg(test)]
        Milestone::Terminal(kind) => terminal_label(locale, kind),
    }
}

#[cfg(not(test))]
fn milestone_label(_: Locale, milestone: Milestone) -> &'static str {
    match milestone {}
}

pub(super) struct Controls {
    pub(super) reading: FocusHandle,
    pub(super) back: FocusHandle,
    pub(super) scroll: ScrollHandle,
}

impl Controls {
    /// Create these for one presentation visit, not for a reused run id.
    pub(super) fn new(cx: &App) -> Self {
        Self {
            reading: cx.focus_handle().tab_stop(true),
            back: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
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

fn scroll_reading(scroll: &ScrollHandle, key: &str, w: &mut Window) -> bool {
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

pub(super) struct NativeReport<'a> {
    pub(super) identity: RunIdentity,
    pub(super) report: &'a RunReport,
    pub(super) stop: StopProgress,
    pub(super) outputs_visible: bool,
}

pub(super) fn render_native_report(
    native: NativeReport<'_>,
    controls: &Controls,
    (locale, theme): (Locale, Theme),
    on_back: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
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
    let diagnostic = match failure {
        Some(Failure::StaleRevision) => Diagnostic::RevisionChanged,
        Some(Failure::UnsupportedAction) => Diagnostic::UnsupportedAction,
        Some(Failure::MissingValue) => Diagnostic::InputsUnavailable,
        Some(_) if gate == Gate::Refused => Diagnostic::PreflightRefused,
        Some(_) => Diagnostic::Protected,
        None => Diagnostic::NoReport,
    };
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
        on_back,
    )
}

fn native_report_details(native: NativeReport<'_>, locale: Locale, theme: Theme) -> Div {
    let report = native.report;
    let mut details = div().flex().flex_col().min_w_0().gap_2();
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
    let remediation = match report.terminal {
        NativeTerminal::Rejected(Failure::UnsupportedAction) => Some(label(
            locale,
            "Use only supported in-memory Trim, Replace, or literal If steps; review both branches.",
            "Chỉ dùng bước Trim, Replace hoặc If với điều kiện cố định đã hỗ trợ; kiểm tra cả hai nhánh.",
        )),
        NativeTerminal::Rejected(Failure::InvalidBinding | Failure::MissingValue) => Some(label(
            locale,
            "Check typed inputs and make sure each Text source is available before this step.",
            "Kiểm tra kiểu đầu vào và bảo đảm nguồn Văn bản có trước bước này.",
        )),
        NativeTerminal::Rejected(Failure::EmptyPattern)
        | NativeTerminal::Failed(Failure::EmptyPattern) => Some(label(
            locale,
            "Set a non-empty Find value in Replace.",
            "Nhập giá trị Tìm không trống cho Replace.",
        )),
        NativeTerminal::Rejected(Failure::Limit) | NativeTerminal::Failed(Failure::Limit) => {
            Some(label(
                locale,
                "Reduce the workflow size or the amount of Text supplied to this run.",
                "Giảm kích thước quy trình hoặc lượng Văn bản đưa vào lượt chạy này.",
            ))
        }
        _ => None,
    };
    if let Some(remediation) = remediation {
        details = details.child(
            div()
                .id("run-results-remediation")
                .role(Role::Status)
                .child(remediation),
        );
    }

    if let Some(node) = &report.rejected_node {
        details = details.child(format!(
            "{}: {}",
            label(locale, "Rejected step", "Bước bị từ chối"),
            node.as_str()
        ));
    }
    let mut outputs = div()
        .id("run-results-native-outputs")
        .role(Role::List)
        .aria_label(label(locale, "Workflow outputs", "Đầu ra quy trình"))
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1();
    if report.terminal == NativeTerminal::Succeeded && !report.outputs.is_empty() {
        let reveal = native.outputs_visible && native.stop == StopProgress::Unrequested;
        for (index, (id, value)) in report.outputs.iter().enumerate() {
            let kind = match value {
                Value::Text(_) => label(locale, "Text", "Văn bản"),
                Value::Boolean(_) => label(locale, "Boolean", "Luận lý"),
            };
            let caption = format!("{} · {kind}", id.as_str());
            let selector = format!("run-results-output-{}", id.as_str());
            let mut row = div()
                .id(("run-results-native-output-row", index))
                .debug_selector(move || selector.clone())
                .role(Role::ListItem)
                .aria_label(caption.clone())
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .border_1()
                .border_color(rgb(theme.border))
                .rounded(px(metrics::DIALOG_RADIUS))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .min_w_0()
                        .truncate()
                        .child(caption),
                );
            if reveal {
                let (value, clipped) = match value {
                    Value::Text(text) => bounded_text(text),
                    Value::Boolean(true) => (label(locale, "True", "Đúng").to_owned(), false),
                    Value::Boolean(false) => (label(locale, "False", "Sai").to_owned(), false),
                };
                row = row.child(
                    div()
                        .id(("run-results-native-value", index))
                        .role(Role::Label)
                        .aria_label(value.clone())
                        .min_w_0()
                        .whitespace_normal()
                        .child(if value.is_empty() {
                            label(locale, "Empty Text value", "Giá trị Văn bản trống").to_owned()
                        } else {
                            value
                        }),
                );
                if clipped {
                    row = row.child(div().text_color(rgb(theme.muted)).child(label(
                        locale,
                        "Preview limited to 160 characters",
                        "Xem trước tối đa 160 ký tự",
                    )));
                }
            } else {
                row = row.child(div().text_color(rgb(theme.muted)).child(label(
                    locale,
                    "Value withheld",
                    "Đã ẩn giá trị",
                )));
            }
            outputs = outputs.child(row);
        }
    } else {
        outputs = outputs.child(label(
            locale,
            "No workflow outputs published",
            "Chưa công bố đầu ra quy trình",
        ));
    }
    let text = label(
        locale,
        "Recent steps in observed order",
        "Các bước gần đây theo thứ tự ghi nhận",
    );
    let mut history = div()
        .id("run-results-native-history")
        .role(Role::List)
        .aria_label(text)
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .border_t_1()
        .border_color(rgb(theme.border))
        .pt_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(text));
    if report.events.is_empty() {
        history = history.child(label(
            locale,
            "No step events reported",
            "Chưa ghi nhận sự kiện bước",
        ));
    }
    for (index, event) in report
        .events
        .iter()
        .enumerate()
        .skip(report.events.len().saturating_sub(HISTORY_LIMIT))
    {
        let phase = match event.phase {
            Phase::Started => label(locale, "Started", "Đã bắt đầu"),
            Phase::Completed => label(locale, "Completed", "Đã hoàn tất"),
            Phase::Selected(lensweft_editor::Branch::Then) => {
                label(locale, "Then selected", "Đã chọn nhánh Thì")
            }
            Phase::Selected(lensweft_editor::Branch::Else) => {
                label(locale, "Else selected", "Đã chọn nhánh Khác")
            }
        };
        let detail = format!(
            "{} · {} · {phase}",
            locale.quantity(index + 1),
            event.node.as_str()
        );
        history = history.child(
            div()
                .id(("run-results-native-history-row", index))
                .role(Role::ListItem)
                .aria_label(detail.clone())
                .min_w_0()
                .truncate()
                .child(detail),
        );
    }
    details.child(outputs).child(history)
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
    render_impl(selected, source, controls, (locale, theme), None, on_back)
}

fn render_impl(
    selected: Option<RunIdentity>,
    source: Source<'_>,
    controls: &Controls,
    (locale, theme): (Locale, Theme),
    native: Option<NativeReport<'_>>,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let projection = Projection::current(selected, source);
    #[cfg(test)]
    let fixture = projection.availability == Availability::Fixture;
    #[cfg(not(test))]
    let fixture = false;
    let title = label(locale, "Run results", "Kết quả lượt chạy");
    let back_label = label(locale, "Back", "Quay lại");
    let reading = controls.reading.clone();
    let back = controls.back.clone();
    let scroll = controls.scroll.clone();
    let back_callback = Rc::new(on_back);
    let escape_callback = back_callback.clone();
    let mut list = div()
        .id(stable_element("run-results-reading", &reading, selected))
        .debug_selector(|| "run-results-reading".into())
        .track_focus(&reading)
        .track_scroll(&scroll)
        .focus_visible(move |el| theme.focus_ring(el))
        .aria_label(title)
        .aria_keyshortcuts("PageUp PageDown Home End")
        .overflow_hidden()
        .overflow_y_scroll()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .on_key_down(move |event, w, c| {
            if reading.is_focused(w)
                && !event.prefer_character_input
                && event.keystroke.modifiers == Default::default()
                && scroll_reading(&scroll, &event.keystroke.key, w)
            {
                w.prevent_default();
                c.stop_propagation();
            }
        });
    if let Some(report) = projection.report {
        let (intermediate, final_value) = report.displayable_text();
        let preflight = match report.gate {
            Gate::Unreported => label(
                locale,
                "Preflight not reported",
                "Chưa ghi nhận kiểm tra trước chạy",
            ),
            Gate::Ready => label(locale, "Preflight ready", "Đã kiểm tra trước chạy"),
            Gate::Refused => label(locale, "Preflight refused", "Kiểm tra trước chạy từ chối"),
        };
        list = list
            .child(
                div()
                    .id("run-results-status")
                    .debug_selector(|| "run-results-status".into())
                    .role(Role::Status)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(status_label(locale, &report)),
            )
            .child(div().child(preflight))
            .when(
                report.status.connection == Connection::Disconnected
                    && report.status.terminal.is_some(),
                |list| {
                    list.child(div().text_color(rgb(theme.muted)).child(label(
                        locale,
                        "Connection unavailable; showing previously observed status",
                        "Mất kết nối; đang hiển thị trạng thái đã ghi nhận",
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
                            "Stop acknowledged; end not observed",
                            "Đã tiếp nhận yêu cầu dừng; chưa ghi nhận kết thúc",
                        ),
                        _ => label(
                            locale,
                            "Stop requested; end not observed",
                            "Đã yêu cầu dừng; chưa ghi nhận kết thúc",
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
            .child(
                div()
                    .id("run-results-diagnostic")
                    .child(diagnostic_label(locale, report.diagnostic)),
            )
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
                list.child(native_report_details(native, locale, theme))
            });
    } else {
        let message = match projection.availability {
            Availability::SelectionChanged => label(
                locale,
                "Selection changed; no result shown",
                "Đã đổi lựa chọn; không hiển thị kết quả",
            ),
            _ => label(
                locale,
                "No Runtime receipt connected",
                "Chưa có biên nhận thực thi được kết nối",
            ),
        };
        list = list.child(
            div()
                .id("run-results-unavailable")
                .role(Role::Status)
                .child(message),
        );
    }
    let escape_reading = controls.reading.clone();
    let escape_back = controls.back.clone();
    dialog_shell("runtime-run-results", title, theme)
        .key_context("RuntimeRunResults")
        .on_action(move |_: &super::Dismiss, w, c| {
            if w.is_window_active() && (escape_reading.is_focused(w) || escape_back.is_focused(w)) {
                escape_callback(w, c);
            } else {
                c.propagate();
            }
        })
        .child(
            div()
                .flex_none()
                .p_3()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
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
        .child(list)
        .child(
            div().flex_none().flex().justify_end().p_3().child(
                button(theme, stable_element("run-results-back", &back, selected))
                    .debug_selector(|| "run-results-back".into())
                    .track_focus(&back)
                    .aria_label(back_label)
                    .px_2()
                    .child(back_label)
                    .on_click(move |_, w, c| {
                        if w.is_window_active() {
                            back_callback(w, c);
                        }
                    }),
            ),
        )
}

#[cfg(test)]
mod tests {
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
        assert_eq!(status, "Disconnected; final outcome unreported");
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
