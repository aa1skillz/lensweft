//! The controls of the camera, in the lower right corner of the canvas. They
//! stand in a column at its edge, because a workflow goes down the middle, and
//! lie in a row only where the canvas is too low for that. No camera or
//! document mutations.
use super::*;

/// Under them, as beside them.
pub(super) const VERTICAL_SPACE: f32 = metrics::SPACE_8;
/// Between the two groups.
pub(super) const GAP: f32 = 8.;

/// Around the column, and what one control of it takes.
pub(super) const EDGE: f32 = 6.;
/// Wide enough for "100%" at the size of the other text.
const CELL: (f32, f32) = (38., 30.);
/// The six that always stand there, two for steps inside another step, the way
/// back and the sign of a partial fit.
const MOST_CELLS: f32 = 10.;
/// Below this a card (270) has no room beside a column and stands off its middle.
const LEAST_WIDTH: f32 = 370.;

/// The size of one control in a column, or None where the canvas is too small.
pub(super) fn column((width, height): (f32, f32), line: f32) -> Option<(f32, f32)> {
    let cell = (CELL.0.max(line + 8.), CELL.1.max(line + 4.));
    // The buttons of a closed panel stand in the upper corner.
    let room = height - adaptive::PANEL_HEAD - 4. * EDGE;
    (width >= LEAST_WIDTH && MOST_CELLS * cell.1 <= room).then_some(cell)
}

pub(super) struct Footer {
    pub(super) cell: f32,
    pub(super) percent: f32,
    pub(super) chevron: bool,
    /// How much of the text size is left for the percentage.
    pub(super) text: f32,
}

impl Footer {
    /// Overview, the way back and the sign of a partial fit.
    const EXTRA: usize = 3;
    /// Beside the text of the percentage.
    const ROOM: f32 = 14.;

    /// All controls of a column are equally wide.
    pub(super) fn column(cell: f32, text: f32) -> Self {
        Self {
            cell,
            percent: cell,
            chevron: false,
            text: ((cell - 2.) / text).min(1.),
        }
    }

    /// `text` is the width of the widest percentage. Large text widens the
    /// button until nothing else would fit, then it stops growing.
    pub(super) fn measure(pane: f32, text: f32) -> Self {
        // The least target is 28 DIP, in the narrowest canvas too.
        let (cell, least) = if pane < 320. { (28., 46.) } else { (32., 54.) };
        let mut footer = Self {
            cell,
            percent: 0.,
            chevron: false,
            text: 1.,
        };
        let most = (pane - footer.width(Self::EXTRA)).max(least);
        // Prefer the full number to a chevron on a narrow canvas.
        let with_chevron = text + Self::ROOM + metrics::GLYPH + metrics::SPACE_4;
        footer.chevron = with_chevron <= most;
        if footer.chevron {
            footer.percent = with_chevron.max(least);
        } else {
            footer.percent = (text + Self::ROOM).clamp(least, most);
            footer.text = ((footer.percent - Self::ROOM) / text).min(1.);
        }
        footer
    }

    /// Both groups with `extra` buttons beside Layout, their outlines, and the
    /// room to the edges of the canvas.
    pub(super) fn width(&self, extra: usize) -> f32 {
        (3 + extra) as f32 * self.cell + self.percent + 4. + GAP + 2. * metrics::SPACE_8
    }
}

/// The two groups share one surface.
pub(super) fn group(stands: bool) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .when(stands, |group| group.flex_col())
}

/// Plus or minus, as large as the drawings beside it.
pub(super) fn sign(plus: bool, color: u32) -> Div {
    let line = || div().absolute().rounded_full().bg(rgb(color));
    div()
        .relative()
        .size(px(metrics::GLYPH))
        .child(line().left(px(3.)).top(px(7.)).w(px(10.)).h(px(1.5)))
        .when(plus, |sign| {
            sign.child(line().left(px(7.25)).top(px(2.75)).w(px(1.5)).h(px(10.)))
        })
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
    fn every_canvas_button_fits_the_narrowest_canvas_and_the_largest_text() {
        for (pane, text) in [(242., 32.), (242., 75.), (420., 75.), (900., 32.)] {
            let f = Footer::measure(pane, text);
            assert!(f.cell >= 28.);
            assert!(f.width(Footer::EXTRA) <= pane, "{pane} {text}");
            // The text never reaches over minus and plus.
            assert!(text * f.text + 4. <= f.percent, "{pane} {text}");
        }
        assert_eq!(Footer::measure(242., 32.).text, 1.);
        assert_eq!(Footer::measure(420., 75.).text, 1.);
    }
}
