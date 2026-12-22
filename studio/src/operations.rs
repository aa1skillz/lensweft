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
use gpui::{
    Context, ElementId, FocusHandle, FontWeight, KeyDownEvent, Modifiers, Role, Window, div, point,
    prelude::*, px, rgb,
};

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

struct SourceCard {
    id: &'static str,
    jump_id: &'static str,
    title: Msg,
    description: Msg,
}

const SOURCE_CARDS: [SourceCard; 5] = [
    SourceCard {
        id: "operations-workers",
        jump_id: "operations-jump-workers",
        title: Msg::OpsWorkers,
        description: Msg::OpsWorkersUnavailable,
    },
    SourceCard {
        id: "operations-schedules",
        jump_id: "operations-jump-schedules",
        title: Msg::NavSchedules,
        description: Msg::OpsSchedulesUnavailable,
    },
    SourceCard {
        id: "operations-queues",
        jump_id: "operations-jump-queues",
        title: Msg::NavQueues,
        description: QUEUE_UNAVAILABLE,
    },
    SourceCard {
        id: "operations-attention",
        jump_id: "operations-jump-attention",
        title: ATTENTION,
        description: ATTENTION_UNAVAILABLE,
    },
    SourceCard {
        id: "operations-history",
        jump_id: "operations-jump-history",
        title: HISTORY,
        description: HISTORY_UNAVAILABLE,
    },
];

const JUMP_TO_SOURCE: Msg = Msg::Source("Go to a source", "Đến một nguồn");
const SOURCE_SHORTCUTS: Msg = Msg::Source(
    "With Source status focused, press 1–5 to jump and Home to return to this list.",
    "Khi vùng Trạng thái nguồn có tiêu điểm, nhấn 1–5 để chuyển và Home để về danh sách.",
);

impl Studio {
    /// A dormant Operations view must not take focus from Live Summary or
    /// from the existing app-owned Stop/Restore route, even before its
    /// next paint. No Queue source, command or grant is installed here.
    pub(super) fn operations_blocked_by_live(&self) -> bool {
        #[cfg(test)]
        {
            self.live_presentation.is_some() || self.lab_summary_guarded()
        }
        #[cfg(not(test))]
        {
            self.live_presentation.is_some()
        }
    }

    fn jump_to_operations_source(
        &self,
        card: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if card >= SOURCE_CARDS.len()
            || !self.is_current_operations_control(STATUSES, painted, window)
        {
            return;
        }
        let Some(state) = &self.settings else { return };
        window.focus(painted, cx);
        // The directory is child 0. Reuse GPUI's measured child bounds,
        // including wrapping and cards taller than the actual scroll aperture.
        state.scroll.scroll_to_item(card + 1);
        cx.notify();
    }

    pub(super) fn operations_dialog(
        &self,
        state: &Settings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = |msg| self.locale.label(msg);
        let status = |source: &SourceCard| {
            let id = source.id;
            let (title, description) = (label(source.title), label(source.description));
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
        let button = |index: usize, id: &'static str, text| {
            let title = label(text);
            let painted_control = state.controls[index].clone();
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
                .on_click(cx.listener(move |s, _, w, c| {
                    s.choose_painted_operations_control(index, &painted_control, w, c);
                }))
        };
        let scroll = state.scroll.clone();
        let status_focus = state.controls[STATUSES].clone();
        let directory =
            div()
                .id("operations-source-directory")
                .debug_selector(|| "operations-source-directory".into())
                .role(Role::Group)
                .aria_label(label(JUMP_TO_SOURCE))
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label(JUMP_TO_SOURCE)),
                )
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(label(SOURCE_SHORTCUTS)),
                )
                .child(div().flex().flex_wrap().gap_1().children(
                    SOURCE_CARDS.iter().enumerate().map(|(index, source)| {
                        let id = source.jump_id;
                        let caption = format!("{} · {}", index + 1, label(source.title));
                        let painted = status_focus.clone();
                        let element = ElementId::from((ElementId::from(&painted), id.to_owned()));
                        button_base(theme, element)
                            .debug_selector(move || id.into())
                            .role(Role::Button)
                            // The status group is the single Tab stop; 1–5 has
                            // the same behavior as these pointer shortcuts.
                            .tab_stop(false)
                            .aria_label(caption.clone())
                            .max_w_full()
                            .h_auto()
                            .min_h(px(metrics::BUTTON))
                            .px_2()
                            .py_1()
                            .border_color(rgb(theme.control_outline))
                            .hover(move |d| d.bg(rgb(theme.hover)))
                            .child(caption)
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.jump_to_operations_source(index, &painted, w, c);
                            }))
                    }),
                ));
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
                    .aria_description(label(SOURCE_SHORTCUTS))
                    .track_focus(&state.controls[STATUSES])
                    .focus_visible(move |style| theme.focus_ring(style))
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&state.scroll)
                    .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                        if !s.is_current_operations_control(STATUSES, &status_focus, w)
                            || !status_focus.is_focused(w)
                            || event.keystroke.modifiers != Modifiers::default()
                        {
                            return;
                        }
                        if let Ok(number) = event.keystroke.key.parse::<usize>()
                            && (1..=SOURCE_CARDS.len()).contains(&number)
                        {
                            if !event.is_held {
                                s.jump_to_operations_source(number - 1, &status_focus, w, c);
                            }
                            w.prevent_default();
                            c.stop_propagation();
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
                    .child(directory)
                    .children(SOURCE_CARDS.iter().map(status)),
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

    #[gpui::test]
    fn prior_operations_click_cannot_act_on_reopened_dormant_view(cx: &mut TestAppContext) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.update(|w, c| {
            studio.update(c, |s, c| w.focus(&s.search_trigger, c));
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.operations");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("operations-queues").is_some());
        let (retired, stopped_scroll) = studio.read_with(cx, |s, _| {
            let controls = &s.settings.as_ref().unwrap().controls;
            (controls[RESOURCES].clone(), controls[STATUSES].clone())
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.operations");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        studio.update_in(cx, |s, w, c| {
            let settings = s.settings.as_ref().unwrap();
            assert_ne!(settings.controls[RESOURCES], retired);
            assert!(!s.is_current_operations_control(STATUSES, &stopped_scroll, w));
            assert!(settings.controls[CLOSE].is_focused(w));
            s.choose_painted_operations_control(RESOURCES, &retired, w, c);
            assert!(s.settings.as_ref().unwrap().controls[CLOSE].is_focused(w));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("operations-dialog").is_some());
        assert!(cx.debug_bounds("workspace-dialog").is_none());
        cx.simulate_keystrokes("tab enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("workspace-dialog").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
    }

    #[gpui::test]
    fn live_priority_retires_dormant_operations_without_stale_focus_restore(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            super::super::bind_keys(c);
            crate::input::bind_keys(c);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.live_execution");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("live-presentation").is_some());

        // Exercise the existing open entry with a source-free passive Summary.
        let panel = studio.update_in(cx, |s, w, c| {
            s.open_operations(w, c);
            assert!(s.settings.is_none());
            let exact_summary = s.live_presentation.take().unwrap();
            // Test-only event ordering: hold the Summary while mounting
            // Operations and then deliver the existing Show Studio action.
            s.open_operations(w, c);
            exact_summary
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("operations-dialog").is_some());
        let retired = studio.read_with(cx, |s, _| {
            s.settings.as_ref().unwrap().controls[LIVE].clone()
        });
        studio.update_in(cx, move |s, w, c| {
            s.live_presentation = Some(panel);
            s.show_live_studio(w, c);
            assert!(
                s.settings.is_none(),
                "priority must retire, not only obscure Operations"
            );
            s.choose_painted_operations_control(LIVE, &retired, w, c);
            assert!(s.settings.is_none());
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("operations-dialog").is_none());
        assert!(cx.debug_bounds("live-presentation").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.live_summary_recovery_focus()
                    .is_some_and(|f| f.is_focused(w) && f.is_rendered(w))
            );
            assert!(!s.lab_owner_overlay_active());
        });
    }
}

#[cfg(test)]
mod passive_operations_return_tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn passive_live_returns_to_exact_operations_visit_without_reusing_old_controls(
        cx: &mut TestAppContext,
    ) {
        cx.update(super::super::bind_keys);
        cx.update(crate::input::bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_accessibility_activation();
        cx.update(|w, _| w.activate_window());
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        let action = "execution-return-operations";
        for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.operations");
            cx.simulate_keystrokes("enter shift-tab end");
            cx.run_until_parked();
            let (old_control, scroll) = studio.read_with(cx, |s, _| {
                let page = s.settings.as_ref().expect("SETUP: Operations");
                let offset = page.scroll.offset();
                assert!(offset.y < px(0.), "SETUP: Sources body must scroll");
                (page.controls[LIVE].clone(), offset)
            });
            cx.simulate_keystrokes("shift-tab enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("operations-dialog").is_none());
            assert!(cx.debug_bounds("execution-summary").is_some());
            assert!(cx.debug_bounds("execution-operation-detail").is_none());
            cx.debug_bounds(action)
                .expect("PASSIVE_OPERATIONS_RETURN_MISSING");

            if locale == Locale::En {
                // Controller preview remains a preview, not a second Operations route.
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                assert!(cx.debug_bounds(action).is_none());
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                assert!(cx.debug_bounds(action).is_some());
            }
            cx.simulate_keystrokes("shift-tab");
            cx.run_until_parked();
            let target = cx.debug_bounds(action).unwrap();
            let dialog = cx.debug_bounds("live-presentation").unwrap();
            assert!(dialog.contains(&target.center()));
            if locale == Locale::En {
                cx.simulate_keystrokes("enter");
            } else {
                cx.simulate_click(target.center(), Modifiers::default());
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.settings.as_ref().expect("same Operations visit");
                assert_eq!(page.scroll.offset(), scroll);
                assert!(page.controls[LIVE].is_focused(w));
                assert_ne!(page.controls[LIVE], old_control);
                assert!(!s.is_current_operations_control(LIVE, &old_control, w));
                assert!(s.live_presentation.is_none() && s.lab_run.is_none());
                assert!(s.wave_k_observation.is_none() && s.test_panel.is_none());
                assert!(s.floating_window_id(c).is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone()
                    ),
                    before,
                );
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));

            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.live_execution");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("execution-summary").is_some());
            assert!(cx.debug_bounds(action).is_none());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
    }
}

#[cfg(test)]
mod passive_resources_return_tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn resources_opened_from_operations_returns_to_same_sources_visit(cx: &mut TestAppContext) {
        cx.update(super::super::bind_keys);
        cx.update(crate::input::bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_accessibility_activation();
        cx.update(|w, _| w.activate_window());
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        });
        let action = "workspace-back-operations";
        for (locale, dark, caption) in [
            (Locale::En, false, "Back to Operations"),
            (Locale::Vi, true, "Quay lại Vận hành"),
        ] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.operations");
            cx.simulate_keystrokes("enter shift-tab end");
            cx.run_until_parked();
            let (old_control, scroll) = studio.read_with(cx, |s, _| {
                let state = s.settings.as_ref().expect("SETUP: Operations");
                let offset = state.scroll.offset();
                assert!(offset.y < px(0.), "SETUP: Sources body must scroll");
                (state.controls[RESOURCES].clone(), offset)
            });
            cx.simulate_keystrokes("shift-tab shift-tab enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("operations-dialog").is_none());
            assert!(cx.debug_bounds("workspace-dialog").is_some());
            assert!(cx.debug_bounds("workspace-close").is_some());
            cx.debug_bounds(action)
                .expect("PASSIVE_RESOURCES_OPERATIONS_BACK_MISSING");
            cx.update(|w, _| {
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == caption
                }));
            });

            if locale == Locale::En {
                // A supported nested detour does not replace the original
                // Operations visit. Manager Back remains ordinary Workspace Back.
                let (manager, original_manager, reverse_tabs, details) = cx.update(|w, c| {
                    let s = studio.read(c);
                    let state = s.settings.as_ref().unwrap();
                    let manager = state
                        .rows
                        .iter()
                        .position(|row| {
                            matches!(row.intent, super::super::workflow_manager::Intent::Manager)
                        })
                        .unwrap();
                    assert!(state.controls[0].is_rendered(w) && state.controls[0].is_focused(w));
                    let details = &state
                        .template_details
                        .as_ref()
                        .expect("Resources Starter Details")
                        .paint;
                    assert!(details.is_rendered(w));
                    (
                        manager,
                        state.controls[manager].clone(),
                        state.controls.len() - manager,
                        details.clone(),
                    )
                });
                // Resources Starter Details is a real focus stop between
                // the first row and Close, outside the ordinary controls ring.
                cx.simulate_keystrokes("shift-tab");
                cx.run_until_parked();
                cx.update(|w, _| assert!(details.is_rendered(w) && details.is_focused(w)));
                cx.simulate_keystrokes("shift-tab ".repeat(reverse_tabs).trim_end());
                cx.run_until_parked();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let state = s.settings.as_ref().unwrap();
                    assert!(state.controls[manager].is_focused(w));
                    assert!(state.controls[manager] == original_manager);
                    assert!(original_manager.is_rendered(w));
                });
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                assert!(cx.debug_bounds("manager-find").is_some());
                assert!(cx.debug_bounds(action).is_none());
                cx.simulate_keystrokes("shift-tab shift-tab enter");
                cx.run_until_parked();
                assert!(cx.debug_bounds("manager-find").is_none());
                assert!(cx.debug_bounds(action).is_some());
                let forward_tabs = cx.update(|w, c| {
                    let s = studio.read(c);
                    let state = s.settings.as_ref().unwrap();
                    assert!(matches!(
                        state.rows[manager].intent,
                        super::super::workflow_manager::Intent::Manager
                    ));
                    assert!(state.controls[manager].is_focused(w));
                    assert!(state.controls[manager].is_rendered(w));
                    assert!(state.controls[manager] != original_manager);
                    assert!(
                        state.workspace_back_target()
                            == Some(super::super::settings::WorkspaceBackTarget::Operations)
                    );
                    state.rows.len() - manager
                });
                cx.simulate_keystrokes("tab ".repeat(forward_tabs).trim_end());
                cx.run_until_parked();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let state = s.settings.as_ref().unwrap();
                    assert!(state.controls[state.rows.len()].is_focused(w));
                    assert!(state.controls[state.rows.len()].is_rendered(w));
                });
                cx.simulate_keystrokes("enter");
            } else {
                let back = cx.debug_bounds(action).unwrap();
                let dialog = cx.debug_bounds("workspace-dialog").unwrap();
                assert!(dialog.contains(&back.center()));
                cx.simulate_click(back.center(), Modifiers::default());
            }
            cx.run_until_parked();
            assert!(cx.debug_bounds("operations-dialog").is_some());
            assert!(cx.debug_bounds("workspace-dialog").is_none());
            cx.update(|w, c| {
                let s = studio.read(c);
                let state = s.settings.as_ref().expect("same Operations visit");
                assert_eq!(state.scroll.offset(), scroll);
                assert!(state.controls[RESOURCES].is_focused(w));
                assert!(!s.is_current_operations_control(RESOURCES, &old_control, w));
                assert!(s.live_presentation.is_none() && s.lab_run.is_none());
                assert!(s.wave_k_observation.is_none() && s.test_panel.is_none());
                let d = s.document.editable().unwrap();
                assert_eq!(
                    (
                        d.workflow_bytes(),
                        d.editor().history_state(),
                        d.selected.clone(),
                    ),
                    before,
                );
            });
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("help.resources");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert!(cx.debug_bounds("workspace-dialog").is_some());
            assert!(cx.debug_bounds(action).is_none());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
    }
}

#[cfg(test)]
mod source_directory_tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn compact_operations_sources_jump_to_real_cards_without_activating_any_panel(
        cx: &mut TestAppContext,
    ) {
        cx.update(super::super::bind_keys);
        cx.update(crate::input::bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        cx.simulate_accessibility_activation();
        cx.update(|w, _| w.activate_window());
        let authored = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().history_state())
        });
        for (locale, dark, card, reason) in [
            (Locale::En, false, "operations-history", HISTORY_UNAVAILABLE),
            (Locale::Vi, true, "operations-queues", QUEUE_UNAVAILABLE),
        ] {
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("workspace.operations");
            cx.simulate_keystrokes("enter shift-tab");
            cx.run_until_parked();
            let viewport = cx
                .debug_bounds("operations-statuses")
                .expect("SETUP: real Sources scroll body");
            let footer = [
                "operations-resources",
                "operations-live",
                "operations-close",
            ]
            .map(|id| {
                cx.debug_bounds(id)
                    .expect("SETUP: pinned Operations footer")
            });
            cx.debug_bounds("operations-source-directory")
                .expect("OPERATIONS_SOURCE_DIRECTORY_MISSING");
            let before = cx.debug_bounds(card).expect("actual source status");
            assert!(
                before.top() >= viewport.bottom(),
                "SETUP: selected card should start below the viewport: {before:?} in {viewport:?}"
            );
            if locale == Locale::En {
                cx.simulate_keystrokes("5");
            } else {
                let jump = cx.debug_bounds("operations-jump-queues").unwrap();
                assert!(viewport.contains(&jump.center()));
                cx.simulate_click(jump.center(), Modifiers::default());
            }
            cx.run_until_parked();
            let visible = cx.debug_bounds(card).unwrap();
            assert!(visible.top() >= viewport.top() - px(1.));
            assert!(visible.top() < viewport.bottom() - px(20.));
            assert!(visible.top() < before.top());
            cx.update(|w, c| {
                let s = studio.read(c);
                let page = s.settings.as_ref().unwrap();
                assert!(page.controls[STATUSES].is_focused(w));
                assert!(page.scroll.offset().y < px(0.));
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Status"
                        && aria["label"]
                            .as_str()
                            .is_some_and(|s| s.contains(locale.label(reason)))
                }));
                assert!(s.live_presentation.is_none() && s.lab_run.is_none());
                assert!(s.wave_k_observation.is_none() && s.test_panel.is_none());
                assert!(s.floating_window_id(c).is_none());
                let draft = s.document.editable().unwrap();
                assert_eq!(
                    (draft.workflow_bytes(), draft.editor().history_state()),
                    authored
                );
            });
            assert_eq!(
                footer,
                [
                    "operations-resources",
                    "operations-live",
                    "operations-close"
                ]
                .map(|id| cx.debug_bounds(id).unwrap()),
            );
            cx.simulate_keystrokes("home");
            cx.run_until_parked();
            let index = cx.debug_bounds("operations-source-directory").unwrap();
            assert!(index.top() >= viewport.top() && index.top() < viewport.bottom());
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            cx.update(|w, c| assert!(studio.read(c).search_trigger.is_focused(w)));
        }
    }
}
