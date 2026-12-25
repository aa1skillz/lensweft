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

/// "Save Ctrl+S · Saved" as its words, its keys and what follows them.
fn shortcut(label: &str) -> Option<(&str, &str, &str)> {
    let (head, more) = label.split_once(" · ").unwrap_or((label, ""));
    let (words, keys) = head.trim_end().rsplit_once(' ')?;
    let function = keys
        .strip_prefix('F')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    let chord = ["Ctrl+", "Alt+", "Shift+"]
        .iter()
        .any(|start| keys.starts_with(start));
    (function || chord).then_some((words, keys, more))
}

impl Render for RailTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let tip = div()
            .bg(rgb(theme.workspace))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::CAPTION))
            .line_height(px(16.))
            .rounded(px(metrics::CARD_RADIUS))
            .shadow(theme.lifted())
            .px(px(9.))
            .py(px(6.))
            .max_w((window.viewport_size().width - px(32.)).clamp(px(1.), px(320.)));
        let id = match self.kind {
            TipKind::Plain => {
                let Some((words, keys, more)) = shortcut(&self.label) else {
                    return tip.child(self.label.clone()).into_any_element();
                };
                return tip
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(div().min_w_0().child(words.to_owned()))
                            .child(
                                div()
                                    .flex_none()
                                    .px(px(5.))
                                    .rounded(px(metrics::CHIP_RADIUS))
                                    .bg(rgb(theme.hover))
                                    .text_color(rgb(theme.muted))
                                    .child(keys.to_owned()),
                            ),
                    )
                    .when(!more.is_empty(), |tip| {
                        tip.child(
                            div()
                                .mt(px(2.))
                                .text_color(rgb(theme.muted))
                                .child(more.to_owned()),
                        )
                    })
                    .into_any_element();
            }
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

#[cfg(test)]
mod tests {
    use super::shortcut;

    #[test]
    fn a_tip_tells_its_keys_from_its_words() {
        assert_eq!(
            shortcut("Save Ctrl+S · Saved"),
            Some(("Save", "Ctrl+S", "Saved"))
        );
        assert_eq!(shortcut("Run F5"), Some(("Run", "F5", "")));
        assert_eq!(shortcut("Stop the run first"), None);
        assert_eq!(shortcut("Undo · Nothing to undo"), None);
    }
}
