//! The buttons that float over a corner of the canvas. No camera or document
//! mutations.
use super::*;

/// Under them, as beside them.
pub(super) const VERTICAL_SPACE: f32 = metrics::SPACE_8;
/// Between the two groups.
pub(super) const GAP: f32 = 8.;

pub(super) struct Footer {
    pub(super) cell: f32,
    pub(super) percent: f32,
}

impl Footer {
    pub(super) fn measure(pane: f32) -> Self {
        // The least target is 28 DIP, in the narrowest canvas too.
        if pane < 320. {
            Self {
                cell: 28.,
                percent: 46.,
            }
        } else {
            Self {
                cell: 32.,
                percent: 54.,
            }
        }
    }

    /// Both groups with `extra` buttons beside Layout.
    pub(super) fn width(&self, extra: usize) -> f32 {
        (3 + extra) as f32 * self.cell + self.percent + GAP + 2. * metrics::SPACE_8
    }
}

/// One group of buttons on its own ground, so that it reads over a step.
pub(super) fn pill(theme: Theme) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(metrics::CARD_RADIUS))
        .border_1()
        .border_color(rgb(theme.border))
        .bg(rgb(theme.workspace))
        .shadow_sm()
        .occlude()
}

pub(super) fn tooltip_with_keys(
    label: &str,
    action: &dyn gpui::Action,
    window: &Window,
    cx: &App,
) -> String {
    let Some(binding) = window.highest_precedence_binding_for_action(action) else {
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
    fn every_canvas_button_fits_the_narrowest_canvas() {
        let f = Footer::measure(240.);
        assert!(f.cell >= 28.);
        // Layout, and the return and the notice that a fit can leave.
        assert!(f.width(2) <= 240.);
        assert!(Footer::measure(640.).cell >= f.cell);
    }
}
