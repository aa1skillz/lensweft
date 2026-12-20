//! Presentation only. DOT7 Wave J04 exposes evidence about one operation,
//! not an admitted run, authority to hide Studio, or a Stop endpoint.
use super::*;
use crate::wave_k_presentation::{LabObservation, elapsed_text};
use gpui::Modifiers;
use lensweft_runtime::{
    debugger_observation::Snapshot,
    live_observation::{Effect, StopRequest, Terminal, View as WaveView, Withheld},
};

pub(super) const TITLE: Msg = Msg::Source("Live execution", "Theo dõi thực thi");
const RESET_PREVIEW_PLACEMENT: usize = 4;
const RETURN_TO_OPERATIONS: usize = 5;

// The only wired producer is the exact, isolated Wave J fixture under cfg(test).
// These are closed, redacted presentation labels, not runtime status/commands.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Evidence {
    #[default]
    Unavailable,
    Hidden(Hidden),
    WaveK(WaveView),
    Observed {
        latch: Latch,
        outcome: Option<Outcome>,
    },
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Hidden {
    Disconnected,
    Revoked,
    Stale,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Latch {
    NotObserved,
    StopRequested,
    CancelRequested,
    Unavailable,
}

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Outcome {
    TextCompleted,
    TextRefused,
    TextObservedStop,
    TextCancelled,
    TextTimedOut,
    TextStaleRevision,
    DiagnosticAccepted,
    DiagnosticRefused,
    DiagnosticObservedStop,
    EffectUnknown,
}

pub(crate) struct Labels {
    pub heading: &'static str,
    pub request: Option<&'static str>,
    pub outcome: Option<&'static str>,
    pub needs_review: bool,
}

impl Evidence {
    pub fn labels(self, locale: Locale) -> Labels {
        let label = |en, vi| locale.label(Msg::Source(en, vi));
        let mut labels = Labels {
            heading: label("Runtime evidence unavailable", "Chưa có dữ liệu thực thi"),
            request: None,
            outcome: None,
            needs_review: false,
        };
        match self {
            Self::WaveK(view) => return wave_labels(locale, view),
            Self::Unavailable => {}
            Self::Hidden(hidden) => {
                labels.heading = match hidden {
                    Hidden::Disconnected => label("Disconnected", "Mất kết nối"),
                    Hidden::Revoked => label("Access revoked", "Đã thu hồi quyền"),
                    Hidden::Stale => label(
                        "Observation expired or superseded",
                        "Dữ liệu đã hết hạn hoặc bị thay thế",
                    ),
                };
            }
            Self::Observed { latch, outcome } => {
                labels.heading = label("Operation observation", "Quan sát thao tác");
                labels.request = Some(match latch {
                    Latch::NotObserved => label("No request observed", "Chưa ghi nhận yêu cầu"),
                    Latch::StopRequested => label("Stop requested", "Đã yêu cầu dừng"),
                    Latch::CancelRequested => label("Cancellation requested", "Đã yêu cầu hủy"),
                    Latch::Unavailable => {
                        label("Request state unavailable", "Chưa rõ trạng thái yêu cầu")
                    }
                });
                labels.outcome = Some(match outcome {
                    None => label(
                        "No action result observed",
                        "Chưa ghi nhận kết quả thao tác",
                    ),
                    Some(Outcome::TextCompleted) => {
                        label("Text action completed", "Thao tác văn bản đã hoàn tất")
                    }
                    Some(Outcome::TextRefused) => {
                        label("Text action refused", "Thao tác văn bản bị từ chối")
                    }
                    Some(Outcome::TextObservedStop) => {
                        label("Action observed Stop", "Thao tác đã ghi nhận lệnh dừng")
                    }
                    Some(Outcome::TextCancelled) => label("Action cancelled", "Thao tác đã hủy"),
                    Some(Outcome::TextTimedOut) => {
                        label("Action timed out", "Thao tác hết thời gian")
                    }
                    Some(Outcome::TextStaleRevision) => {
                        label("Revision mismatch", "Phiên bản không khớp")
                    }
                    Some(Outcome::DiagnosticAccepted) => {
                        label("Diagnostic accepted", "Đã nhận bản ghi thử")
                    }
                    Some(Outcome::DiagnosticRefused) => {
                        label("Diagnostic refused", "Bản ghi thử bị từ chối")
                    }
                    Some(Outcome::DiagnosticObservedStop) => label(
                        "Diagnostic observed Stop",
                        "Bộ ghi thử đã ghi nhận lệnh dừng",
                    ),
                    Some(Outcome::EffectUnknown) => label(
                        "Effect unknown. Review required.",
                        "Chưa rõ tác động. Cần kiểm tra.",
                    ),
                });
                labels.needs_review = outcome == Some(Outcome::EffectUnknown);
            }
        }
        labels
    }
}

fn wave_labels(locale: Locale, view: WaveView) -> Labels {
    let l = |en, vi| locale.label(Msg::Source(en, vi));
    let mut labels = Labels {
        heading: "",
        request: None,
        outcome: None,
        needs_review: false,
    };
    labels.heading = match view {
        WaveView::Detached => l("Observation detached", "Đã tách chế độ quan sát"),
        WaveView::Awaiting => l("Awaiting observation", "Đang chờ dữ liệu quan sát"),
        WaveView::Disconnected => l("Disconnected", "Mất kết nối"),
        WaveView::Revoked => l("Access revoked", "Đã thu hồi quyền"),
        WaveView::Expired => l("Observation expired", "Dữ liệu quan sát đã hết hạn"),
        WaveView::Observed(facts) => {
            labels.needs_review = facts.effect == Effect::Unknown;
            labels.request = Some(match facts.stop {
                StopRequest::Unobserved => l("No request observed", "Chưa ghi nhận yêu cầu"),
                StopRequest::Requested => l("Stop requested", "Đã yêu cầu dừng"),
                StopRequest::Accepted => l(
                    "Stop request accepted; completion not confirmed",
                    "Đã chấp nhận yêu cầu dừng; chưa xác nhận đã dừng",
                ),
            });
            labels.outcome = Some(match facts.terminal {
                None => l(
                    "No action result observed",
                    "Chưa ghi nhận kết quả thao tác",
                ),
                Some(Terminal::Completed) => {
                    l("Text action completed", "Thao tác văn bản đã hoàn tất")
                }
                Some(Terminal::ObservedStop) => {
                    l("Action observed Stop", "Thao tác đã ghi nhận lệnh dừng")
                }
                Some(Terminal::Cancelled) => l("Action cancelled", "Thao tác đã hủy"),
                Some(Terminal::TimedOut) => l("Action timed out", "Thao tác hết thời gian"),
                Some(Terminal::Refused) => l("Action refused", "Thao tác bị từ chối"),
                Some(Terminal::StaleRevision) => l("Revision mismatch", "Phiên bản không khớp"),
                Some(Terminal::PublicationWithheld(Withheld::StopAccepted)) => l(
                    "Output withheld after Stop request acceptance",
                    "Không công bố kết quả sau khi chấp nhận yêu cầu dừng",
                ),
                Some(Terminal::PublicationWithheld(Withheld::Cancelled)) => l(
                    "Output withheld by cancellation",
                    "Không công bố kết quả do yêu cầu hủy",
                ),
                Some(Terminal::PublicationWithheld(Withheld::TimedOut)) => l(
                    "Output withheld at deadline",
                    "Không công bố kết quả khi hết hạn",
                ),
                Some(Terminal::PublicationWithheld(Withheld::Refused)) => l(
                    "Output withheld by owner",
                    "Chủ phiên không cho công bố kết quả",
                ),
            });
            if labels.needs_review {
                l(
                    "Effect unknown. Review required.",
                    "Chưa rõ tác động. Cần kiểm tra.",
                )
            } else {
                l("Operation observation", "Quan sát thao tác")
            }
        }
    };
    labels
}

#[cfg(test)]
#[derive(Clone, Copy)]
enum LabAction {
    Stop,
    Restore,
    Refresh,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Mode {
    #[default]
    Studio,
    ControllerPreview,
}

pub(super) struct Panel {
    evidence: Evidence,
    mode: Mode,
    restore: Option<FocusHandle>,
    buttons: [FocusHandle; 6],
    operations_return: Option<super::settings::OperationsReturn>,
    scroll: gpui::ScrollHandle,
    // Preview has three presentation controls. Operation detail is summary-only.
    reveal_bounds: [Rc<std::cell::Cell<Option<Bounds<Pixels>>>>; 3],
    preview_reset_bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    operations_return_bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    placement: crate::floating_controller::PreviewPlacement,
}

impl Panel {
    fn preview_control_bounds(
        &self,
        n: usize,
    ) -> Option<Rc<std::cell::Cell<Option<Bounds<Pixels>>>>> {
        match n {
            RESET_PREVIEW_PLACEMENT => Some(self.preview_reset_bounds.clone()),
            RETURN_TO_OPERATIONS => Some(self.operations_return_bounds.clone()),
            _ => self.reveal_bounds.get(n).cloned(),
        }
    }

    fn reveal_preview_control(&self, n: usize, w: &mut Window) {
        let Some(target) = self.preview_control_bounds(n).and_then(|b| b.get()) else {
            return;
        };
        if !self.buttons[n].is_rendered(w) || !self.buttons[n].is_focused(w) {
            return;
        }
        let view = self.scroll.bounds();
        if view.size.height <= px(0.) || target.size.height <= px(0.) {
            return;
        }
        // Canvas reports already scroll-adjusted paint bounds.
        let offset = self.scroll.offset();
        let shift =
            (view.top() - target.top()).max(px(0.)) - (target.bottom() - view.bottom()).max(px(0.));
        let y = (offset.y + shift).clamp(-self.scroll.max_offset().y, px(0.));
        if y != offset.y {
            self.scroll.set_offset(point(offset.x, y));
            w.refresh();
        }
    }
}

impl Studio {
    /// No LabSession or command endpoint can enter the Studio render tree.
    #[cfg(test)]
    pub(crate) fn set_wave_k_observation(
        &mut self,
        observer: Option<LabObservation>,
        cx: &mut Context<Self>,
    ) {
        self.wave_k_observation = observer;
        cx.notify();
    }

    pub(super) fn wave_k_debugger(&self) -> Option<(WaveView, Option<Rc<Snapshot>>)> {
        self.wave_k_observation
            .as_ref()
            .map(LabObservation::debugger)
    }

    pub(super) fn open_live_presentation(
        &mut self,
        restore: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.live_presentation.is_some()
            || self.binding_lens.is_some()
            || self.variables.is_some()
            || self.test_panel.is_some()
        {
            return;
        }
        self.cancel_resize();
        self.cancel_navigation();
        cx.stop_active_drag(window);
        let panel = Panel {
            evidence: Evidence::Unavailable,
            mode: Mode::Studio,
            restore,
            buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            scroll: gpui::ScrollHandle::new(),
            reveal_bounds: std::array::from_fn(|_| Rc::new(std::cell::Cell::new(None))),
            preview_reset_bounds: Rc::default(),
            operations_return: None,
            operations_return_bounds: Rc::default(),
            placement: Default::default(),
        };
        window.focus(&panel.buttons[0], cx);
        self.live_presentation = Some(panel);
        #[cfg(test)]
        self.recover_lab_in_studio(window, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn lab_summary_visible(&self, window: &Window) -> bool {
        window.is_visible()
            && self
                .live_presentation
                .as_ref()
                .is_some_and(|panel| panel.mode == Mode::Studio)
    }

    #[cfg(test)]
    pub(super) fn lab_summary_mounted(&self, window: &Window) -> bool {
        self.lab_summary_visible(window)
            && self
                .live_presentation
                .as_ref()
                .is_some_and(|panel| panel.buttons[0].is_rendered(window))
    }

    fn close_live_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.lab_summary_guarded() {
            return;
        }
        let Some(panel) = self.live_presentation.take() else {
            return;
        };
        #[cfg(test)]
        {
            self.retired_lab_stop = false;
        }
        // The underlying editor is absent from the current dispatch tree.
        // Restore its captured handle as it mounts, then check the new tree.
        let restore = panel.restore.unwrap_or_else(|| self.focus.clone());
        window.focus(&restore, cx);
        cx.on_next_frame(window, move |_, w, c| {
            c.on_next_frame(w, move |s, w, c| {
                if s.live_presentation.is_none() && restore.is_focused(w) && !restore.is_rendered(w)
                {
                    w.focus(&s.focus, c);
                }
            });
        });
        cx.notify();
    }

    fn toggle_live_presentation(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.lab_summary_guarded() {
            return;
        }
        if let Some(panel) = &mut self.live_presentation {
            panel.mode = match panel.mode {
                Mode::Studio => {
                    panel.buttons[RESET_PREVIEW_PLACEMENT] = cx.focus_handle().tab_stop(true);
                    Mode::ControllerPreview
                }
                Mode::ControllerPreview => {
                    panel.buttons[RETURN_TO_OPERATIONS] = cx.focus_handle().tab_stop(true);
                    Mode::Studio
                }
            };
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(super) fn live_summary_recovery_focus(&self) -> Option<FocusHandle> {
        self.live_presentation
            .as_ref()
            .map(|panel| panel.buttons[0].clone())
    }

    /// Restore the summary independently of native activation or focus.
    #[cfg(test)]
    pub(super) fn restore_live_summary(&mut self, cx: &mut Context<Self>) {
        if self.live_presentation.is_some() {
            self.retire_operations_for_live();
        }
        if let Some(panel) = &mut self.live_presentation {
            panel.mode = Mode::Studio;
            cx.notify();
        }
    }

    pub(super) fn show_live_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_presentation.is_some() {
            self.retire_operations_for_live();
        }
        if let Some(panel) = &mut self.live_presentation {
            panel.mode = Mode::Studio;
            window.focus(&panel.buttons[0], cx);
            cx.notify();
        }
        #[cfg(test)]
        self.recover_lab_in_studio(window, cx);
    }

    pub(super) fn live_operation_detail_available(&self) -> bool {
        #[cfg(test)]
        if self.lab_details_blocked() {
            return false;
        }
        self.wave_k_debugger()
            .is_some_and(|(view, _)| view != WaveView::Detached)
    }

    pub(super) fn restore_live_operation_summary(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.retire_operations_for_live();
        let return_to_detail = panel.mode == Mode::Studio && self.live_operation_detail_available();
        window.focus(&panel.buttons[if return_to_detail { 3 } else { 0 }], cx);
        self.live_presentation = Some(panel);
        #[cfg(test)]
        self.recover_lab_in_studio(window, cx);
        cx.notify();
    }

    fn passive_operations_route_current(&self, panel: &Panel, cx: &App) -> bool {
        #[cfg(test)]
        if self.lab_run.is_some() || self.lab_summary_guarded() {
            return false;
        }
        panel.mode == Mode::Studio
            && panel.evidence == Evidence::Unavailable
            && self.wave_k_observation.is_none()
            && self.settings.is_none()
            && self.test_panel.is_none()
            && self.variables.is_none()
            && self.binding_lens.is_none()
            && self.debugger.is_none()
            && !self.blocked(cx)
    }

    pub(super) fn retain_passive_operations_return(
        &mut self,
        visit: super::settings::OperationsReturn,
        cx: &mut Context<Self>,
    ) {
        if self.live_presentation.as_ref().is_some_and(|panel| {
            self.passive_operations_route_current(panel, cx) && visit.matches(self)
        }) && let Some(panel) = &mut self.live_presentation
        {
            panel.operations_return = Some(visit);
            cx.notify();
        }
    }

    fn passive_operations_return_available(&self, panel: &Panel, cx: &App) -> bool {
        self.passive_operations_route_current(panel, cx)
            && panel
                .operations_return
                .as_ref()
                .is_some_and(|visit| visit.matches(self))
    }

    fn return_to_passive_operations(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active()
            || !self.live_presentation.as_ref().is_some_and(|panel| {
                &panel.buttons[RETURN_TO_OPERATIONS] == painted
                    && painted.is_rendered(window)
                    && self.passive_operations_return_available(panel, cx)
            })
        {
            return;
        }
        // Do not run ordinary Escape's opener restoration over the replacement.
        if let Some(mut panel) = self.live_presentation.take()
            && let Some(visit) = panel.operations_return.take()
        {
            self.resume_passive_operations(visit, window, cx);
        }
    }

    fn reset_moved_preview_position(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(test)]
        if self.lab_summary_guarded() {
            return;
        }
        let Some(panel) = self.live_presentation.as_mut().filter(|panel| {
            panel.mode == Mode::ControllerPreview
                && &panel.buttons[RESET_PREVIEW_PLACEMENT] == painted
                && painted.is_rendered(window)
                && window.is_window_active()
        }) else {
            return;
        };
        if panel.placement.reset_preview_position() {
            panel.buttons[RESET_PREVIEW_PLACEMENT] = cx.focus_handle().tab_stop(true);
            window.focus(&panel.buttons[0], cx);
            panel.reveal_preview_control(0, window);
            cx.notify();
        }
    }

    fn choose_live_action(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        match n {
            0 => self.toggle_live_presentation(cx),
            1 => self.close_live_presentation(window, cx),
            2 => {
                // Native preview is safe to open without an admitted run.
                // A trusted host may later supply its own Floating receiver.
                self.open_floating_controller(Rc::new(|_| None), window, cx);
            }
            3 => self.open_live_operation_detail(window, cx),
            _ => {}
        }
    }

    #[cfg(test)]
    fn choose_lab_action(
        &mut self,
        action: LabAction,
        window: &mut Window,
        mount: &super::lab_stop::Mount,
        cx: &mut Context<Self>,
    ) {
        match action {
            LabAction::Stop => self.request_studio_lab_stop(window, mount, cx),
            LabAction::Restore => self.restore_studio_lab_stop(window, mount, cx),
            LabAction::Refresh => self.refresh_studio_lab_observation(window, mount, cx),
        };
    }

    pub(super) fn live_presentation_view(
        &self,
        panel: &Panel,
        theme: Theme,
        _window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let l = |en, vi| locale.label(Msg::Source(en, vi));
        let heading = locale.label(TITLE);
        let preview = panel.mode == Mode::ControllerPreview;
        #[cfg(test)]
        let (guarded, recovery_status, retired) = (
            self.lab_summary_guarded(),
            self.lab_recovery_status(),
            self.retired_lab_stop,
        );
        #[cfg(not(test))]
        let (guarded, recovery_status, retired): (bool, Option<bool>, bool) = (false, None, false);
        let access_detail = !preview && self.live_operation_detail_available();
        let reset_preview = preview && !guarded && panel.placement.has_moved();
        let return_operations = self.passive_operations_return_available(panel, cx);
        let toggle = if preview {
            l("Show Studio summary", "Hiện tóm tắt Studio")
        } else {
            l("Preview controller", "Xem thử bộ điều khiển")
        };
        let close = l("Back to workflow", "Quay lại quy trình");
        let launch = l("Open controller window", "Mở cửa sổ điều khiển");
        let control = |id: &'static str, text: &'static str, n: usize| {
            let painted = panel.buttons[n].clone();
            let element = if matches!(n, RESET_PREVIEW_PLACEMENT | RETURN_TO_OPERATIONS) {
                ElementId::from((ElementId::from(&painted), id.to_owned()))
            } else {
                ElementId::from(id)
            };
            button(theme, element)
                .debug_selector(move || id.into())
                .track_focus(&panel.buttons[n])
                .when_some(panel.preview_control_bounds(n), |d, bounds| {
                    d.relative().child(
                        canvas(move |paint, _, _| bounds.set(Some(paint)), |_, (), _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                })
                .aria_label(text)
                .when(guarded && matches!(n, 0 | 1), |d| {
                    d.text_color(rgb(theme.muted))
                        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                })
                .px_2()
                .child(text)
                .on_click(cx.listener(move |this, _, w, c| {
                    if n == RESET_PREVIEW_PLACEMENT {
                        this.reset_moved_preview_position(&painted, w, c);
                    } else if n == RETURN_TO_OPERATIONS {
                        this.return_to_passive_operations(&painted, w, c);
                    } else {
                        this.choose_live_action(n, w, c);
                    }
                }))
        };
        let observed = self
            .wave_k_observation
            .as_ref()
            .map(LabObservation::evidence);
        let evidence = observed
            .as_ref()
            .map_or(panel.evidence, |fact| Evidence::WaveK(fact.view));
        let elapsed = observed
            .as_ref()
            .and_then(super::debugger::measured_elapsed);
        #[cfg(test)]
        let scoped_view = self.studio_lab_view(_window);
        #[cfg(test)]
        let (evidence, elapsed) = if let Some(view) = scoped_view {
            // Exact selected Wave N facts do not carry an adapter duration.
            // Never borrow time from a different, even apparently equal, view.
            (Evidence::WaveK(view), None)
        } else if self.lab_owner_overlay_active() {
            // Another surface is selected, or its old attachment is retired:
            // do not fall back to unrelated S16 output or duration.
            (Evidence::Unavailable, None)
        } else {
            (evidence, elapsed)
        };
        #[cfg(not(test))]
        let scoped_control = false;
        #[cfg(test)]
        let scoped_control = scoped_view.is_some();
        #[cfg(test)]
        let lab_stop = if preview {
            None
        } else {
            self.studio_lab_stop(_window)
                .map(|(mount, focus)| (LabAction::Stop, mount, focus))
                .or_else(|| {
                    self.studio_lab_recovery(_window)
                        .map(|(mount, focus)| (LabAction::Restore, mount, focus))
                })
                .or_else(|| {
                    self.studio_lab_refresh(_window)
                        .map(|(mount, focus)| (LabAction::Refresh, mount, focus))
                })
        };
        #[cfg(not(test))]
        let additional_controls = 0;
        #[cfg(test)]
        let additional_controls = usize::from(lab_stop.is_some());
        #[cfg(test)]
        let details_stop = lab_stop.clone();
        #[cfg(not(test))]
        let stop_button: Option<gpui::AnyElement> = None;
        #[cfg(test)]
        let stop_button = lab_stop.map(|(action, mount, focus)| {
            let (id, label) = match action {
                LabAction::Stop => ("studio-lab-stop", l("Stop", "Dừng")),
                LabAction::Restore => (
                    "studio-lab-restore-stop",
                    l("Restore Stop control", "Khôi phục nút Dừng"),
                ),
                LabAction::Refresh => (
                    "studio-lab-refresh",
                    l("Refresh observation", "Làm mới quan sát"),
                ),
            };
            button(theme, id)
                .debug_selector(move || id.into())
                .accessibility_id(id)
                .role(Role::Button)
                .aria_label(label)
                .track_focus(&focus)
                .child(label)
                .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, c| {
                    // A double-click on Refresh or Restore is not a separate
                    // deliberate Stop on the subsequently rendered control.
                    if event.click_count() == 1 {
                        s.choose_lab_action(action, w, &mount, c);
                    }
                }))
                .into_any_element()
        });
        let labels = evidence.labels(locale);
        let visit = panel.buttons[0].clone();
        div()
            .id("live-presentation")
            .debug_selector(|| "live-presentation".into())
            .role(Role::Dialog)
            .aria_label(heading)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&panel.scroll)
            .p_4()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.ink))
            .capture_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                let Some(panel) = s.live_presentation.as_ref() else { return };
                let actions: &[usize] = if guarded {
                    &[2]
                } else if access_detail {
                    &[0, 1, 2, 3]
                } else if reset_preview
                    && panel.buttons[0] == visit
                    && panel.mode == Mode::ControllerPreview
                    && panel.placement.has_moved()
                {
                    &[0, 1, 2, RESET_PREVIEW_PLACEMENT]
                } else if return_operations
                    && panel.buttons[0] == visit
                    && s.passive_operations_return_available(panel, c)
                {
                    &[0, 1, 2, RETURN_TO_OPERATIONS]
                } else {
                    &[0, 1, 2]
                };
                let normal_count = actions.len();
                let focused = actions.iter().position(|&i| panel.buttons[i].is_focused(w));
                #[cfg(test)]
                let focused = if details_stop.as_ref().is_some_and(|(_, _, f)| f.is_focused(w)) {
                    Some(normal_count)
                } else { focused };
                let mods = event.keystroke.modifiers;
                match event.keystroke.key.as_str() {
                    "escape" if mods == Modifiers::default() => s.close_live_presentation(w, c),
                    "tab" if (mods == Modifiers::default() || mods == Modifiers::shift()) => {
                        let count = normal_count + additional_controls;
                        let advance = if mods == Modifiers::shift() { count - 1 } else { 1 };
                        let next = focused.map_or_else(
                            || usize::from(mods == Modifiers::shift()) * (count - 1),
                            |focused| (focused + advance) % count,
                        );
                        if next < normal_count {
                            let n = actions[next];
                            w.focus(&panel.buttons[n], c);
                            if panel.buttons[0] == visit
                                && (n == RETURN_TO_OPERATIONS || preview && panel.mode == Mode::ControllerPreview)
                            {
                                panel.reveal_preview_control(n, w);
                            }
                        }
                        #[cfg(test)]
                        if next == normal_count && let Some((_, _, stop)) = details_stop.as_ref() {
                            w.focus(stop, c);
                        }
                    }
                    "enter" | "space" if mods == Modifiers::default() && !event.is_held => {
                        if let Some(focused) = focused.filter(|&i| i < normal_count) {
                            let n = actions[focused];
                            if n == RESET_PREVIEW_PLACEMENT {
                                let painted = panel.buttons[n].clone();
                                s.reset_moved_preview_position(&painted, w, c);
                            } else if n == RETURN_TO_OPERATIONS {
                                let painted = panel.buttons[n].clone();
                                s.return_to_passive_operations(&painted, w, c);
                            } else {
                                s.choose_live_action(n, w, c);
                            }
                        }
                        #[cfg(test)]
                        if focused == Some(normal_count) && let Some((action, mount, _)) = details_stop.as_ref() {
                            s.choose_lab_action(*action, w, mount, c);
                        }
                    }
                    arrow @ ("left" | "right" | "up" | "down")
                        if mods == Modifiers::alt() && panel.mode == Mode::ControllerPreview =>
                    {
                        panel.placement.nudge(arrow);
                        c.notify();
                    }
                    _ => return,
                }
                w.prevent_default();
                c.stop_propagation();
            }))
            .child(
                div().flex().flex_col().gap_3().max_w(px(560.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                    .child(if scoped_control {
                        l("One scoped Stop request. Studio stays visible.",
                          "Chỉ gửi yêu cầu dừng đúng phạm vi. Studio vẫn hiện.")
                    } else { l(
                        "Observation only. These views cannot launch, hide Studio or control a run.",
                        "Chỉ quan sát. Các chế độ xem này không thể chạy, ẩn Studio hoặc điều khiển lượt chạy.",
                    ) })
                    .child(div().flex().flex_wrap().gap_2()
                        .child(control("execution-toggle", toggle, 0))
                        .child(control("execution-close", close, 1))
                        .child(control("execution-float-open", launch, 2))
                        .when(access_detail, |d| d.child(control(
                            "execution-operation-detail",
                            locale.label(Msg::DebuggerSessionDetails),
                            3,
                        )))
                        .when(reset_preview, |d| d.child(control(
                            "execution-reset-preview-position",
                            l("Reset preview position", "Đặt lại vị trí xem thử"),
                            RESET_PREVIEW_PLACEMENT,
                        )))
                        .when(return_operations, |d| d.child(control(
                            "execution-return-operations",
                            l("Return to Operations", "Quay lại Vận hành"),
                            RETURN_TO_OPERATIONS,
                        ))))
                    .when(guarded, |d| d.child(
                        div().id("studio-lab-summary-guard").role(Role::Status).text_color(rgb(theme.muted)).child(l(
                            "Keep this summary open while Stop control may still be needed.",
                            "Giữ bản tóm tắt này mở khi vẫn có thể cần dùng nút Dừng.",
                        ))
                    ))
                    .when_some(self.floating_window_notice(cx), |d, msg| d.child(
                        div().id("execution-float-status").role(Role::Status)
                            .aria_label(locale.label(msg)).child(locale.label(msg))
                    ))
                    .when(preview, |d| {
                        d.child(l(
                            "Drag the preview or use Alt+Arrow keys to move it within this panel.",
                            "Kéo bản xem thử hoặc dùng Alt + phím mũi tên để di chuyển trong bảng này.",
                        )).child(crate::floating_controller::preview(locale, theme, evidence, &panel.placement))
                    })
                    .when(!preview, |d| {
                        d.child(div()
                            .id("execution-summary").debug_selector(|| "execution-summary".into())
                            .role(Role::Status).flex().flex_col().gap_1().p_3()
                            .bg(rgb(theme.panel)).border_1().border_color(rgb(theme.border))
                            .child(labels.heading)
                            .when_some(labels.request, |d, request| d.child(request))
                            .when_some(labels.outcome, |d, outcome| d.child(
                                div().when(labels.needs_review, |d| d.text_color(rgb(theme.danger))).child(outcome)
                            ))
                            .when_some(elapsed, |d, elapsed| d.child(div()
                                .id("execution-adapter-elapsed")
                                .debug_selector(|| "execution-adapter-elapsed".into())
                                .child(format!("{} · {}", l("Adapter elapsed", "Thời gian chạy bộ xử lý"), elapsed_text(elapsed)))))
                            .when(stop_button.is_none(), |d| {
                                d.child(l("Run controls unavailable", "Không có quyền điều khiển lượt chạy"))
                            })
                            .when_some(recovery_status, |d, failed| {
                                let message = if failed {
                                    l("Stop control was not restored. No request was sent.",
                                      "Chưa khôi phục nút Dừng. Không gửi yêu cầu nào.")
                                } else {
                                    l("Restore the control before making a separate Stop request.",
                                      "Khôi phục nút điều khiển trước khi gửi yêu cầu Dừng riêng.")
                                };
                                d.child(div().id("studio-lab-recovery-status").role(Role::Status).child(message))
                            })
                            .when(retired, |d| d.child(
                                div().id("studio-lab-retired-status").role(Role::Status).child(l(
                                    "The owner retired this Stop route. No request was sent.",
                                    "Chủ phiên đã thu hồi đường điều khiển Dừng. Không gửi yêu cầu nào.",
                                ))
                            ))
                            .when_some(stop_button, |d, button| d.child(button)))
                    })
            )
    }
}

#[cfg(test)]
#[path = "live_presentation_test.rs"]
mod tests;
