//! R3 canvas framing presentation only. No camera or document mutations.
use super::*;

pub(super) const EDGE: f32 = 8.;
pub(super) const VERTICAL_SPACE: f32 = 5.;
const LABEL_WIDTH: f32 = 640.;
const FRAME_CAP: f32 = 148.;
/// Icon, gap and the longest usual name. Below this the icons stand alone.
const LABEL_ROOM: f32 = 112.;

pub(super) struct Footer {
    pub(super) cell: f32,
    pub(super) reset: f32,
    pub(super) layout: f32,
    pub(super) separate_reset: bool,
    pub(super) framing_labels: bool,
    pub(super) framing: f32,
    pub(super) framing_icon: f32,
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
        let cell: f32 = if dense { 26. } else { 32. };
        // R4-11: framing affordances need a distinct 28 DIP hit target.
        let framing_icon = cell.max(28.);
        let reset = if dense { 42. } else { 52. };
        let separate_reset = pane >= 440.;
        let layout = cell;
        // The framing group has at most four controls. Even if some are
        // currently unavailable, reserve their slots so label changes never
        // move a right-anchored target into another row or over the pane edge.
        let fixed = 2. * cell
            + reset
            + layout
            + if separate_reset { cell } else { 0. }
            + slider_width
            + if return_to_previous { framing_icon } else { 0. }
            + parent_width
            + 3.; // existing separator and panel border
        let share = ((pane - 2. * EDGE - fixed) / 4.).floor();
        let framing_labels = pane >= LABEL_WIDTH && share >= LABEL_ROOM;
        let framing = if framing_labels {
            share.min(FRAME_CAP)
        } else {
            framing_icon
        };
        Self {
            cell,
            reset,
            layout,
            separate_reset,
            framing_labels,
            framing,
            framing_icon,
            room_with_compact_framing: fixed + 4. * framing_icon,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r4_dense_footer_reserves_28dip_framing_even_with_fit_feedback_and_return() {
        let f = Footer::measure(304., 0., true, 24.);
        assert_eq!(f.cell, 26.);
        assert_eq!(f.framing_icon, 28.);
        assert_eq!(f.framing, 28.);
        assert!(f.room_with_compact_framing <= 304. - 2. * EDGE);
        assert_eq!(
            f.room_with_compact_framing,
            2. * f.cell + f.reset + f.layout + f.framing_icon + 24. + 3. + 4. * f.framing
        );
        let wider = Footer::measure(640., 0., true, 24.);
        assert!(wider.framing >= wider.framing_icon);
        assert!(wider.framing_icon >= 28.);
    }
}
