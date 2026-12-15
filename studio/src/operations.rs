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
use gpui::{Context, FontWeight, Role, div, prelude::*, px, rgb};

pub(super) const RESOURCES: usize = 0;
pub(super) const CLOSE: usize = 1;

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
                .px_3()
                .border_color(rgb(theme.control_outline))
                .hover(move |s| s.bg(rgb(theme.hover)))
                .child(title)
                .on_click(cx.listener(move |s, _, w, c| s.choose_setting(index, w, c)))
        };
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
                    .min_h_0()
                    .overflow_y_scroll()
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
                    )),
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
}
