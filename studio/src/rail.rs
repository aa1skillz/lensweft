use super::Studio;
use crate::style::{Theme, metrics};
use gpui::{App, Context, Focusable, Role, Window, div, prelude::*, px, rgb};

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
            // Without `occlude`: a press goes to the card below the tip.
            .when(
                matches!(self.kind, TipKind::DocumentTitle | TipKind::FlowNode),
                |tip| tip.line_clamp(8),
            )
            // Hoverable authored metadata can be read without taking focus.
            .when(
                matches!(
                    self.kind,
                    TipKind::PropertiesScope | TipKind::PropertiesBinding | TipKind::StatusDetail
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
}
