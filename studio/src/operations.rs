//! Read-only availability for Operations surfaces that have no authorized
//! source in this build. Never count rows, imply idle workers, or offer actions
//! that could change the execution environment.
use super::{
    Studio, button_base,
    settings::{Settings, dialog_shell},
};
use crate::{
    catalog::Msg,
    style::{Theme, metrics},
};
use gpui::{Context, FontWeight, KeyDownEvent, Modifiers, Role, div, point, prelude::*, px, rgb};

pub(super) const RESOURCES: usize = 0;
pub(super) const LIVE: usize = 1;
pub(super) const STATUSES: usize = 2;
pub(super) const CLOSE: usize = 3;

const SOURCE_STATUS: Msg = Msg::Source("Source status", "Trạng thái nguồn");
const ATTENTION: Msg = Msg::Source("Attention", "Cần chú ý");
const HISTORY: Msg = Msg::Source("Run History", "Lịch sử lượt chạy");
const QUEUE_UNAVAILABLE: Msg = Msg::Source(
    "No authorized queue source is connected. Studio cannot tell which work is waiting.",
    "Chưa kết nối nguồn hàng đợi được cấp quyền. Studio không biết công việc nào đang chờ.",
);
const ATTENTION_UNAVAILABLE: Msg = Msg::Source(
    "No authorized Attention source is connected. Studio cannot tell which work needs review.",
    "Chưa kết nối nguồn Cần chú ý được cấp quyền. Studio không biết công việc nào cần xem xét.",
);
const HISTORY_UNAVAILABLE: Msg = Msg::Source(
    "No authorized Run History source is connected. Live execution does not replace saved history.",
    "Chưa kết nối nguồn lịch sử lượt chạy được cấp quyền. Màn theo dõi không thay thế lịch sử đã lưu.",
);

impl Studio {
    pub(super) fn operations_dialog(
        &self,
        state: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = |msg| self.locale.label(msg);
        let status = |id: &'static str, title, description| {
            let (title, description) = (label(title), label(description));
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Status)
                .aria_label(format!("{title}. {description}"))
                .flex_none()
                .p_3()
                .bg(rgb(theme.panel))
                .border_1()
                .border_color(rgb(theme.border))
                .rounded(px(metrics::CONTROL_RADIUS))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(rgb(theme.muted)).child(description))
        };
        let button = |index, id: &'static str, text| {
            let title = label(text);
            button_base(theme, id)
                .debug_selector(move || id.into())
                .track_focus(&state.controls[index])
                .aria_label(title)
                .max_w_full()
                .min_w_0()
                .h_auto()
                .min_h(px(metrics::BUTTON))
                .px_3()
                .py_1()
                .border_color(rgb(theme.control_outline))
                .hover(move |s| s.bg(rgb(theme.hover)))
                .child(div().min_w_0().child(title))
                .on_click(cx.listener(move |s, _, w, c| s.choose_setting(index, w, c)))
        };
        let scroll = state.scroll.clone();
        let status_focus = state.controls[STATUSES].clone();
        dialog_shell("operations-dialog", label(Msg::OpsTitle), theme)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .text_size(px(metrics::HEADING))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(Msg::OpsTitle)),
            )
            .child(
                div()
                    .id("operations-statuses")
                    .debug_selector(|| "operations-statuses".into())
                    .role(Role::Group)
                    .aria_label(label(SOURCE_STATUS))
                    .track_focus(&state.controls[STATUSES])
                    .focus_visible(move |style| theme.focus_ring(style))
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .on_key_down(cx.listener(move |_, event: &KeyDownEvent, w, c| {
                        if !status_focus.is_focused(w)
                            || event.keystroke.modifiers != Modifiers::default()
                        {
                            return;
                        }
                        let current = scroll.offset().y;
                        let page = scroll.bounds().size.height;
                        let end = -scroll.max_offset().y;
                        let next = match event.keystroke.key.as_str() {
                            "up" => current + px(24.),
                            "down" => current - px(24.),
                            "pageup" => current + page,
                            "pagedown" => current - page,
                            "home" => px(0.),
                            "end" => end,
                            _ => return,
                        };
                        scroll.set_offset(point(px(0.), next.clamp(end, px(0.))));
                        c.notify();
                        w.prevent_default();
                        c.stop_propagation();
                    }))
                    .flex()
                    .flex_col()
                    .p_4()
                    .gap_2()
                    .child(status(
                        "operations-workers",
                        Msg::OpsWorkers,
                        Msg::OpsWorkersUnavailable,
                    ))
                    .child(status(
                        "operations-schedules",
                        Msg::NavSchedules,
                        Msg::OpsSchedulesUnavailable,
                    ))
                    .child(status(
                        "operations-queues",
                        Msg::NavQueues,
                        QUEUE_UNAVAILABLE,
                    ))
                    .child(status(
                        "operations-attention",
                        ATTENTION,
                        ATTENTION_UNAVAILABLE,
                    ))
                    .child(status("operations-history", HISTORY, HISTORY_UNAVAILABLE)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .child(button(RESOURCES, "operations-resources", Msg::Resources))
                    .child(button(
                        LIVE,
                        "operations-live",
                        super::live_presentation::TITLE,
                    ))
                    .child(button(CLOSE, "operations-close", Msg::Close)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn operations_distinguishes_no_source_and_returns_without_mutation(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("a enter x enter");
        let original = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo());
            draft.editor().document().clone()
        });
        for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.operations");
            cx.simulate_keystrokes("enter");
            for selector in [
                "operations-dialog",
                "operations-workers",
                "operations-schedules",
                "operations-resources",
                "operations-close",
            ] {
                let bounds = cx.debug_bounds(selector).expect(selector);
                assert!(bounds.top() >= px(0.) && bounds.bottom() <= px(430.));
            }
            cx.update(|w, c| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                let aria = |role, text: &str| {
                    nodes.values().any(|node| {
                        let a = &node["aria"];
                        a["role"] == role && a["label"].as_str().is_some_and(|s| s.contains(text))
                    })
                };
                assert!(aria("Dialog", locale.label(Msg::OpsTitle)));
                assert!(aria("Status", locale.label(Msg::OpsWorkersUnavailable)));
                assert!(aria("Status", locale.label(Msg::OpsSchedulesUnavailable)));
                assert!(studio.read(c).settings.as_ref().unwrap().controls[CLOSE].is_focused(w));
            });
            cx.simulate_keystrokes("f5 ctrl-s ctrl-z tab enter");
            assert!(cx.debug_bounds("operations-dialog").is_none());
            assert!(
                cx.debug_bounds("workspace-dialog").is_some(),
                "Resources is a real route"
            );
            cx.simulate_keystrokes("escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.test_panel.is_none() && !s.file_busy);
                assert!(s.search_trigger.is_focused(w));
                assert_eq!(
                    s.document.editable().unwrap().editor().document(),
                    &original
                );
            });
        }
    }

    #[gpui::test]
    fn operations_statuses_scroll_at_compact_size_and_live_route_remains_passive(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_accessibility_activation();
        let before = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.is_dirty(),
                draft.editor().undo_depth(),
            )
        });
        for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.operations");
            cx.simulate_keystrokes("enter");
            let footer = [
                "operations-resources",
                "operations-live",
                "operations-close",
            ];
            let controls = footer.map(|id| cx.debug_bounds(id).expect(id));
            for bounds in controls {
                assert!(bounds.left() >= px(0.) && bounds.right() <= px(352.));
                assert!(bounds.top() >= px(0.) && bounds.bottom() <= px(320.));
            }
            cx.simulate_keystrokes("shift-tab enter end");
            cx.run_until_parked();
            let body = cx
                .debug_bounds("operations-statuses")
                .expect("Sources body");
            let history = cx
                .debug_bounds("operations-history")
                .expect("History status after End");
            assert!(history.top() >= body.top() && history.bottom() <= body.bottom());
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.settings.as_ref().expect("scope is still Operations");
                assert!(page.controls[STATUSES].is_focused(w));
                assert!(page.scroll.offset().y < px(0.));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for reason in [
                    QUEUE_UNAVAILABLE,
                    ATTENTION_UNAVAILABLE,
                    HISTORY_UNAVAILABLE,
                ] {
                    let reason = locale.label(reason);
                    assert!(nodes.values().any(|node| {
                        let aria = &node["aria"];
                        aria["role"] == "Status"
                            && aria["label"].as_str().is_some_and(|s| s.contains(reason))
                    }));
                }
            });
            for (i, id) in footer.into_iter().enumerate() {
                assert_eq!(cx.debug_bounds(id), Some(controls[i]));
            }
            cx.simulate_keystrokes("home");
            cx.update(|_, c| {
                let s = studio.read(c);
                assert_eq!(s.settings.as_ref().unwrap().scroll.offset().y, px(0.));
            });
            if locale == Locale::En {
                cx.simulate_keystrokes("shift-tab enter");
            } else {
                cx.simulate_click(controls[1].center(), Modifiers::default());
            }
            cx.run_until_parked();
            assert!(cx.debug_bounds("operations-dialog").is_none());
            assert!(cx.debug_bounds("execution-summary").is_some());
            assert!(cx.debug_bounds("execution-operation-detail").is_none());
            assert!(cx.debug_bounds("studio-lab-stop").is_none());
            assert!(cx.debug_bounds("floating-window").is_none());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(w.is_visible() && s.search_trigger.is_focused(w));
                assert!(s.settings.is_none() && s.live_presentation.is_none());
                assert!(s.lab_run.is_none() && s.wave_k_observation.is_none());
                assert!(s.test_panel.is_none() && !s.file_busy);
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before.0);
                assert_eq!(draft.is_dirty(), before.1);
                assert_eq!(draft.editor().undo_depth(), before.2);
            });
        }
    }
}
