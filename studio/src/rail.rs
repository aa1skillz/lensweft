use super::Studio;
use crate::{
    catalog::Locale,
    style::{Icon, Theme, metrics},
};
use gpui::{App, Context, Focusable, Role, Window, div, prelude::*, px, rgb};

const DESTINATIONS: [(&str, Icon, [&str; 2]); 7] = [
    ("workflows", Icon::Workflows, ["Workflows", "Quy trình"]),
    ("runs", Icon::Runs, ["Runs", "Lần chạy"]),
    (
        "work_queues",
        Icon::Queues,
        ["Work queues", "Hàng đợi công việc"],
    ),
    ("schedules", Icon::Schedules, ["Schedules", "Lịch chạy"]),
    ("templates", Icon::Templates, ["Templates", "Mẫu"]),
    ("resources", Icon::Resources, ["Resources", "Tài nguyên"]),
    ("settings", Icon::Settings, ["Settings", "Cài đặt"]),
];

pub(super) fn reason(locale: Locale) -> &'static str {
    locale.label(["Unavailable in this build", "Chưa có trong bản này"])
}

struct RailTip(String, Theme);

impl Render for RailTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(self.1.panel))
            .text_color(rgb(self.1.ink))
            .border_1()
            .border_color(rgb(self.1.control_outline))
            .p_2()
            .child(self.0.clone())
    }
}

impl Studio {
    pub(super) fn focus_workflow(&self, window: &mut Window, cx: &mut App) {
        if self.picker.is_some() || self.menu.is_some() {
            return;
        }
        if let Some(edit) = &self.property {
            window.focus(&edit.input.focus_handle(cx), cx);
        } else {
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn rail(
        &self,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let viewport = window.viewport_size();
        const ROW: f32 = 68.;
        let compact =
            viewport.width < px(960.) || viewport.height < px(DESTINATIONS.len() as f32 * ROW);
        let locale = self.locale;
        let mut rail = div()
            .id("studio-navigation")
            .role(Role::Navigation)
            .aria_label(locale.label(["Navigation", "Điều hướng"]))
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(px(if compact {
                metrics::COMPACT_RAIL
            } else {
                metrics::RAIL
            }))
            .bg(rgb(theme.panel))
            .border_r_1()
            .border_color(rgb(theme.border))
            .text_size(px(metrics::CAPTION))
            .line_height(px(15.));
        for (id, icon, labels) in DESTINATIONS {
            let current = id == "workflows";
            let name = locale.label(labels);
            let tip = if current {
                name.to_string()
            } else {
                format!("{name} — {}", reason(locale))
            };
            let item = div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .tooltip(move |_, cx| cx.new(|_| RailTip(tip.clone(), theme)).into())
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(if compact { metrics::COMPACT_RAIL } else { ROW }))
                .when(id == "settings", |item| item.mt_auto())
                .child(
                    icon.glyph(if current { theme.accent } else { theme.muted })
                        .size(px(20.)),
                )
                .when(!compact, |item| item.child(div().text_center().child(name)));
            rail = rail.child(if current {
                item.key_context("WorkflowRail")
                    .track_focus(&self.workflow_focus)
                    .aria_selected(true)
                    .bg(rgb(theme.selection))
                    .cursor_pointer()
                    .focus_visible(move |style| theme.focus_ring(style))
                    .on_click(cx.listener(|this, _, window, cx| this.focus_workflow(window, cx)))
            } else {
                item.text_color(rgb(theme.muted))
                    .aria_description(reason(locale))
                    // GPUI 0.3 exposes the AccessKit node here but has no aria_disabled setter.
                    .a11y_synthetic_children(|tree| tree.parent_node().set_disabled())
                    .child(
                        div()
                            .absolute()
                            .right(px(2.))
                            .top(px(4.))
                            .child(Icon::Lock.glyph(theme.muted).size(px(12.))),
                    )
            });
        }
        rail
    }
}
