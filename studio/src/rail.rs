use super::Studio;
use crate::catalog::Msg;
use crate::style::{Icon, Theme, metrics};
use gpui::{App, Context, Focusable, MouseButton, Role, Window, div, prelude::*, px, rgb};

const DESTINATIONS: [(&str, Icon, Msg); 7] = [
    ("workflows", Icon::Workflows, Msg::NavWorkflows),
    ("runs", Icon::Runs, Msg::NavRuns),
    ("work_queues", Icon::Queues, Msg::NavQueues),
    ("schedules", Icon::Schedules, Msg::NavSchedules),
    ("templates", Icon::Templates, Msg::NavTemplates),
    ("resources", Icon::Resources, Msg::NavResources),
    ("settings", Icon::Settings, Msg::NavSettings),
];

#[derive(Clone, Copy)]
enum TipKind {
    Plain,
    DocumentTitle,
    PropertiesScope,
    PropertiesBinding,
}

pub(super) struct RailTip {
    label: String,
    theme: Theme,
    kind: TipKind,
}

impl RailTip {
    pub(super) fn new(label: String, theme: Theme) -> Self {
        Self {
            label,
            theme,
            kind: TipKind::Plain,
        }
    }

    pub(super) fn document_title(label: String, theme: Theme) -> Self {
        Self {
            kind: TipKind::DocumentTitle,
            ..Self::new(label, theme)
        }
    }

    pub(super) fn scope(label: String, theme: Theme) -> Self {
        Self {
            kind: TipKind::PropertiesScope,
            ..Self::new(label, theme)
        }
    }

    pub(super) fn binding(label: String, theme: Theme) -> Self {
        Self {
            kind: TipKind::PropertiesBinding,
            ..Self::new(label, theme)
        }
    }
}

impl Render for RailTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tip = div()
            .bg(rgb(self.theme.panel))
            .text_color(rgb(self.theme.ink))
            .border_1()
            .border_color(rgb(self.theme.control_outline))
            .p_2();
        let id = match self.kind {
            TipKind::Plain => return tip.child(self.label.clone()).into_any_element(),
            TipKind::DocumentTitle => "active-document-title-tip",
            TipKind::PropertiesScope => "properties-scope-tip",
            TipKind::PropertiesBinding => "properties-binding-tip",
        };
        tip.id(id)
            .debug_selector(move || id.into())
            .role(Role::Tooltip)
            .aria_label(self.label.clone())
            .max_w((window.viewport_size().width - px(32.)).clamp(px(1.), px(320.)))
            .text_size(px(metrics::CAPTION))
            .line_height(px(16.))
            .when(matches!(self.kind, TipKind::DocumentTitle), |tip| {
                tip.line_clamp(8)
            })
            // Hoverable authored metadata can be read without taking focus.
            .when(
                matches!(
                    self.kind,
                    TipKind::PropertiesScope | TipKind::PropertiesBinding
                ),
                |tip| {
                    tip.max_h((window.viewport_size().height - px(32.)).max(px(1.)))
                        .overflow_y_scroll()
                        .occlude()
                },
            )
            .child(self.label.clone())
            .into_any_element()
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

    pub(super) fn rail(&self, theme: Theme, width: i32, cx: &Context<Self>) -> impl IntoElement {
        const ROW: f32 = 68.;
        let compact = width < metrics::RAIL as i32 || cx.text_scale_factor() > 1.;
        let locale = self.locale;
        let mut rail = div()
            .id("studio-navigation")
            .role(Role::Navigation)
            .aria_label(locale.label(Msg::Navigation))
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(px(width as f32))
            .bg(rgb(theme.panel))
            .border_r_1()
            .border_color(rgb(theme.border))
            .text_size(px(metrics::CAPTION))
            .line_height(px(15.));
        for (id, icon, labels) in DESTINATIONS {
            let current = id == "workflows";
            let name = locale.label(labels);
            if !current && id != "settings" {
                continue;
            }
            let item = div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .tooltip(move |_, cx| cx.new(|_| RailTip::new(name.to_owned(), theme)).into())
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(if compact { metrics::COMPACT_RAIL } else { ROW }))
                .when(id == "settings", |item| item.mt_auto())
                .child(
                    icon.glyph(if current { theme.accent } else { theme.ink })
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
                item.key_context("SettingsTrigger")
                    .track_focus(&self.settings_trigger)
                    .aria_expanded(self.settings.is_some())
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(theme.hover)))
                    .focus_visible(move |style| theme.focus_ring(style))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
            });
        }
        rail
    }
}
