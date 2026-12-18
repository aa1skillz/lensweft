//! R3 canvas framing presentation only. No camera or document mutations.
use super::*;

pub(super) const EDGE: f32 = 8.;
pub(super) const VERTICAL_SPACE: f32 = 8.;
const LABEL_WIDTH: f32 = 640.;
const FRAME_CAP: f32 = 148.;

pub(super) struct Footer {
    pub(super) cell: f32,
    pub(super) reset: f32,
    pub(super) layout: f32,
    pub(super) layout_label: bool,
    pub(super) framing_labels: bool,
    pub(super) framing: f32,
    pub(super) room_with_compact_framing: f32,
}

impl Footer {
    pub(super) fn measure(
        pane: f32,
        slider_width: f32,
        return_to_previous: bool,
        parent_width: f32,
    ) -> Self {
        let dense = pane < 320.;
        let cell = if dense { 26. } else { 32. };
        let reset = if dense { 42. } else { 52. };
        let layout_label = pane >= 440.;
        let layout = if layout_label { 90. } else { cell };
        let framing_labels = pane >= LABEL_WIDTH;
        // The framing group has at most four controls. Even if some are
        // currently unavailable, reserve their slots so label changes never
        // move a right-anchored target into another row or over the pane edge.
        let fixed = 2. * cell
            + reset
            + layout
            + slider_width
            + if return_to_previous { cell } else { 0. }
            + parent_width
            + 3.; // existing separator and panel border
        let framing = if framing_labels {
            ((pane - 2. * EDGE - fixed) / 4.)
                .floor()
                .clamp(cell, FRAME_CAP)
        } else {
            cell
        };
        Self {
            cell,
            reset,
            layout,
            layout_label,
            framing_labels,
            framing,
            room_with_compact_framing: fixed + 4. * cell,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum FrameIcon {
    Workflow,
    Selection,
    Block,
}

impl FrameIcon {
    pub(super) fn svg(self) -> &'static [u8] {
        // Unmodified Lucide SVGs from the existing pinned Kit assets under
        // Studio's existing Lucide 1.43.0 notice. No new dependency/registry.
        match self {
            Self::Workflow => include_bytes!("footer_icons/scan.svg"),
            Self::Selection => include_bytes!("footer_icons/target.svg"),
            Self::Block => include_bytes!("footer_icons/expand.svg"),
        }
    }

    pub(super) fn glyph(self, theme: Theme) -> gpui_component::Icon {
        gpui_component::Icon::default()
            .data(self.svg())
            .size(px(metrics::GLYPH))
            .text_color(rgb(theme.muted))
    }
}

pub(super) fn caption(glyph: impl IntoElement, label: &'static str, show: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .w_full()
        .px_1()
        .justify_center()
        .child(glyph)
        .when(show, |content| {
            content.child(div().min_w_0().text_ellipsis().child(label))
        })
}

pub(super) fn fit_tooltip_text(label: &str, window: &Window, cx: &App) -> String {
    let Some(binding) = window.highest_precedence_binding_for_action(&Fit) else {
        return label.to_owned();
    };
    let keys = binding
        .keystrokes()
        .iter()
        .map(|key| key.display(cx.platform_info().os).to_string())
        .collect::<Vec<_>>()
        .join(" ");
    if keys.is_empty() {
        label.to_owned()
    } else {
        format!("{label} · {keys}")
    }
}
