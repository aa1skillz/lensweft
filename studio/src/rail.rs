use super::Studio;
use crate::catalog::Msg;
use crate::style::{Icon, Theme, metrics};
use gpui::{
    App, Context, Focusable, FontWeight, MouseButton, Role, Window, div, prelude::*, px, rgb,
};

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
    FlowNode,
    StatusDetail,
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

impl RailTip {
    pub(super) fn flow_node(label: String, theme: Theme) -> Self {
        Self {
            kind: TipKind::FlowNode,
            ..Self::new(label, theme)
        }
    }
}

pub(super) fn status_tip(
    theme: Theme,
    label: &str,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let label = label.to_owned();
    move |_, cx| {
        cx.new(|_| RailTip {
            kind: TipKind::StatusDetail,
            ..RailTip::new(label.clone(), theme)
        })
        .into()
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
            TipKind::FlowNode => "flowchart-node-output-tip",
            TipKind::StatusDetail => "studio-status-detail-tip",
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
                    TipKind::PropertiesScope
                        | TipKind::PropertiesBinding
                        | TipKind::FlowNode
                        | TipKind::StatusDetail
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

/// GPUI's line wrapper may fall back to a grapheme cut when an individual
/// word exceeds the available width. Keep rail words atomic, wrap only
/// between words, and ellipsize an overlong single token instead. The
/// containing native button keeps its existing full localized AX name.
fn rail_label(id: &'static str, name: &str, selected: bool, theme: Theme) -> impl IntoElement {
    div()
        .id(format!("r4-rail-label-{id}"))
        .debug_selector(move || format!("r4-rail-label-{id}"))
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(3.))
        .text_center()
        .text_color(rgb(if selected { theme.accent } else { theme.ink }))
        .when(selected, |label| label.font_weight(FontWeight::SEMIBOLD))
        .children(name.split_whitespace().enumerate().map(|(index, word)| {
            div()
                .id((id, index))
                .debug_selector(move || format!("r4-rail-word-{id}-{index}"))
                .flex_none()
                .max_w_full()
                .truncate()
                .child(word.to_owned())
        }))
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
                .debug_selector(move || format!("r4-rail-item-{id}"))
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
                .when(!compact, |item| {
                    item.child(rail_label(id, name, current, theme))
                });
            rail = rail.child(if current {
                item.key_context("WorkflowRail")
                    .track_focus(&self.workflow_focus)
                    .aria_selected(true)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_2()
                            .bottom_2()
                            .w(px(3.))
                            .bg(rgb(theme.accent)),
                    )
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn r4_rail_wraps_localized_words_without_dividing_labels_or_changing_commands(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(1280.), px(800.)));
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                c.notify();
            });
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let rail = test.debug_bounds("r4-rail-item-workflows").unwrap();
            let label = test.debug_bounds("r4-rail-label-workflows").unwrap();
            assert!(label.left() >= rail.left() && label.right() <= rail.right());
            let first = test.debug_bounds("r4-rail-word-workflows-0").unwrap();
            assert!(first.size.height <= px(16.) && first.size.width > px(0.));
            assert!(first.left() >= label.left() && first.right() <= label.right());
            if locale == Locale::Vi {
                let next = test.debug_bounds("r4-rail-word-workflows-1").unwrap();
                assert!(next.left() >= label.left() && next.right() <= label.right());
                assert!(next.size.height <= px(16.) && next.size.width > px(0.));
            } else {
                assert!(test.debug_bounds("r4-rail-word-workflows-1").is_none());
            }
            let names = |w: &Window| {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                for name in [
                    locale.label(Msg::NavWorkflows),
                    locale.label(Msg::NavSettings),
                ] {
                    assert_eq!(
                        tree["nodes"]
                            .as_object()
                            .unwrap()
                            .values()
                            .filter(|n| n["aria"]["role"] == "Button" && n["aria"]["label"] == name)
                            .count(),
                        1,
                        "{name}"
                    );
                }
            };
            test.simulate_accessibility_activation();
            test.update(|w, _| names(w));
            test.simulate_resize(size(px(640.), px(430.)));
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            assert!(test.debug_bounds("r4-rail-label-workflows").is_none());
            assert!(test.debug_bounds("r4-rail-label-settings").is_none());
            test.update(|w, _| names(w));
            let settings = test.debug_bounds("r4-rail-item-settings").unwrap();
            test.simulate_click(settings.center(), Default::default());
            test.run_until_parked();
            assert!(studio.read_with(test, |s, _| s.settings.is_some()));
            test.simulate_keystrokes("escape");
            test.run_until_parked();
            assert!(studio.read_with(test, |s, _| s.settings.is_none()));
        }
    }
}
