//! Paint geometry for the mounted Flowchart. It operates on device-independent
//! coordinates after zoom; it does not own graph layout or hit targets.

const WIRE_DIPS: f32 = 2.;
const MIN_JOIN_DIPS: f32 = 6.;
const SELECTION_RING: f32 = 2.;
pub(super) const CARD_RADIUS: f32 = super::metrics::CARD_RADIUS;

// R4 supported native L1/L2 presentation. Camera extent and hit targets
// never depend on these screen-size choices.
const LEGIBLE_TEXT_DIPS: f32 = 11.;

pub(super) fn title_size(base: f32, zoom: f32) -> f32 {
    if zoom < 0.75 {
        LEGIBLE_TEXT_DIPS
    } else {
        (base * zoom).max(LEGIBLE_TEXT_DIPS)
    }
}

pub(super) fn caption_size(base: f32, zoom: f32) -> f32 {
    (base * zoom).max(LEGIBLE_TEXT_DIPS)
}

/// A branch name in the empty corner outside its arm. Measured from the fork
/// corner in screen pixels, so readable text at low zoom never reaches a wire,
/// a card or the other arm.
pub(super) fn branch_caption(
    orientation: lensweft_editor::Orientation,
    then_arm: bool,
    label: &'static str,
    zoom: f32,
) -> gpui::Div {
    use gpui::{InteractiveElement, ParentElement, Styled, div, px};
    use lensweft_editor::Orientation::*;
    // Clears the insertion target, which reaches 5 px before the corner at
    // minimum zoom.
    const GAP: f32 = 6.;
    let text = caption_size(11., zoom);
    let place = div()
        .absolute()
        .text_size(px(text))
        .line_height(px((text * 1.3).ceil()))
        .whitespace_nowrap()
        .debug_selector(move || {
            if then_arm {
                "flowchart-branch-then"
            } else {
                "flowchart-branch-else"
            }
            .into()
        })
        .child(label);
    // Vertical: above the fork, outside each arm. Horizontal: before the fork,
    // outside each arm.
    let place = if orientation == Horizontal || then_arm {
        place.right(px(GAP))
    } else {
        place.left(px(GAP))
    };
    if orientation == Vertical || then_arm {
        place.bottom(px(GAP))
    } else {
        place.top(px(GAP))
    }
}

/// What a loop does with its body, between the card and the first gap.
pub(super) fn loop_caption(
    orientation: lensweft_editor::Orientation,
    label: &'static str,
    zoom: f32,
) -> gpui::Div {
    use gpui::{InteractiveElement, ParentElement, Styled, div, px};
    use lensweft_editor::Orientation::*;
    const GAP: f32 = 6.;
    let text = caption_size(11., zoom);
    let place = div()
        .absolute()
        .bottom(px(GAP))
        .text_size(px(text))
        .line_height(px((text * 1.3).ceil()))
        .whitespace_nowrap()
        .debug_selector(|| "flowchart-loop-body".into())
        .child(label);
    match orientation {
        Vertical => place.left(px(GAP)),
        Horizontal => place.right(px(GAP)),
    }
}

pub(super) fn show_detail(zoom: f32) -> bool {
    zoom >= 0.75
}

pub(super) fn show_arrowheads(zoom: f32) -> bool {
    zoom >= 0.60
}

/// A 24 DIP target fits between two cards from here in.
pub(super) fn slot_on_line(zoom: f32) -> bool {
    zoom >= 0.75
}

/// The plus button of one gap: a small disc in the ink of the line it lies on.
pub(super) fn plus(ink: u32, zoom: f32, theme: super::Theme) -> gpui::Div {
    use gpui::{ParentElement, Styled, div, px, rgb};
    let disc = (16. * zoom).clamp(14., 24.);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(disc))
        .rounded_full()
        .bg(rgb(theme.workspace))
        .border_1()
        .border_color(rgb(ink))
        .child(super::Icon::Plus.glyph(ink).size(px(disc - 4.)))
}

const DOT_STEP: f32 = 24.;
const DOT_DIPS: f32 = 2.;

/// Screen distance between two dots, their size and how much of them is left.
/// The dots belong to the canvas, so they spread with zoom. They fade out
/// before they would run together into a grey ground.
pub(super) fn dots(zoom: f32) -> Option<(f32, f32, f32)> {
    let left = ((zoom - 0.45) / 0.3).min(1.);
    (left > 0.).then(|| (DOT_STEP * zoom, (DOT_DIPS * zoom).clamp(1., 3.), left))
}

/// A fine dotted ground under the Flowchart. It moves and scales with the
/// steps, and draws only the dots in view, whatever the size of the workflow.
pub(super) fn grid(
    scroll: gpui::ScrollHandle,
    extent: (f32, f32),
    zoom: f32,
    theme: super::Theme,
) -> gpui::Stateful<gpui::Div> {
    use gpui::{InteractiveElement, ParentElement, Styled, canvas, div};
    div()
        .id("r4-flowchart-grid")
        .debug_selector(|| "r4-flowchart-grid".into())
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let offset = scroll.offset();
                    let first = [
                        (bounds.size.width, extent.0, offset.x),
                        (bounds.size.height, extent.1, offset.y),
                    ]
                    .map(|(view, extent, offset)| {
                        canvas_origin(view.into(), extent * zoom, offset.into())
                    });
                    paint_dots(bounds, first, zoom, theme, window);
                },
            )
            .absolute()
            .size_full(),
        )
}

/// Where the workflow starts in the view. `flowchart_frame` centres one that
/// is smaller than the view, and scrolling moves a larger one.
pub(super) fn canvas_origin(view: f32, extent: f32, offset: f32) -> f32 {
    offset + (view - extent).max(0.) / 2.
}

/// `origin` is where the canvas starts, measured from the view.
fn paint_dots(
    bounds: gpui::Bounds<gpui::Pixels>,
    origin: [f32; 2],
    zoom: f32,
    theme: super::Theme,
    window: &mut gpui::Window,
) {
    use gpui::{Bounds, Hsla, fill, point, px, rgb, size};
    let Some((step, dot, left)) = dots(zoom) else {
        return;
    };
    let ink = Hsla::from(rgb(theme.grid)).opacity(left);
    let device = window.scale_factor();
    let snap = |at: f32| (at * device).round() / device;
    let along = |view: gpui::Pixels, origin: f32| {
        let count = (f32::from(view) / step).ceil() as usize + 1;
        let first = origin.rem_euclid(step) - step;
        (0..=count).map(move |index| snap(first + index as f32 * step - dot / 2.))
    };
    // One layer: no dot has to find its place among the thousand others.
    window.paint_layer(|window| {
        for y in along(bounds.size.height, origin[1]) {
            for x in along(bounds.size.width, origin[0]) {
                let at = bounds.origin + point(px(x), px(y));
                window.paint_quad(
                    fill(Bounds::new(at, size(px(dot), px(dot))), ink).corner_radii(px(dot / 2.)),
                );
            }
        }
    });
}

/// Selection is a ring outside the card, so the card's own border stays free
/// for the run state and nothing inside the card moves.
pub(super) fn selection_ring(theme: super::Theme, identity: &str, zoom: f32) -> gpui::Div {
    use gpui::{InteractiveElement, Styled, div, px, rgb};
    let selector = format!("flowchart-selection-{identity}");
    div()
        .debug_selector(move || selector)
        .absolute()
        .inset(px(-SELECTION_RING - 1.))
        .rounded(px(CARD_RADIUS * zoom + SELECTION_RING))
        .border_2()
        .border_color(rgb(theme.accent))
}

/// Lifts a card off the dotted canvas without a heavier border.
pub(super) fn card_shadow(zoom: f32) -> Vec<gpui::BoxShadow> {
    use gpui::{BoxShadow, hsla, px};
    vec![BoxShadow::new(px(0.), px(1. * zoom), hsla(0., 0., 0., 0.08)).blur_radius(px(3. * zoom))]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaintBox {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

pub(super) fn connector_quad(from: (f32, f32), to: (f32, f32)) -> PaintBox {
    fn axis(a: f32, b: f32) -> (f32, f32) {
        let span = (b - a).abs();
        let width = span.max(WIRE_DIPS);
        (a.min(b) - (width - span) / 2., width)
    }

    let (x, width) = axis(from.0, to.0);
    let (y, height) = axis(from.1, to.1);
    PaintBox {
        x,
        y,
        width,
        height,
    }
}

pub(super) fn join_port(x: f32, y: f32, width: f32, height: f32) -> PaintBox {
    let visible_width = width.max(MIN_JOIN_DIPS);
    let visible_height = height.max(MIN_JOIN_DIPS);
    PaintBox {
        x: x - (visible_width - width) / 2.,
        y: y - (visible_height - height) / 2.,
        width: visible_width,
        height: visible_height,
    }
}

/// The GPUI content mask is already translated by the real scroll transform.
/// Do not cull a route crossing the aperture merely because its endpoints are
/// outside it. Touching edges are retained conservatively.
pub(super) fn intersects_clip(
    bounds: gpui::Bounds<gpui::Pixels>,
    clip: gpui::Bounds<gpui::Pixels>,
) -> bool {
    bounds.right() >= clip.left()
        && bounds.left() <= clip.right()
        && bounds.bottom() >= clip.top()
        && bounds.top() <= clip.bottom()
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PaintCounts {
    pub(super) total: usize,
    pub(super) submitted: usize,
}

#[cfg(test)]
thread_local! {
    static LAST_PAINT: std::cell::Cell<PaintCounts> = const { std::cell::Cell::new(PaintCounts { total: 0, submitted: 0 }) };
}

#[cfg(test)]
pub(super) fn record_paint(counts: PaintCounts) {
    LAST_PAINT.set(counts);
}

#[cfg(test)]
pub(super) fn last_paint() -> PaintCounts {
    LAST_PAINT.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_retains_crossing_wires_and_boundary_touches() {
        use gpui::{Bounds, point, px, size};
        let rect = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let clip = rect(100., 100., 200., 200.);
        assert!(intersects_clip(rect(10., 150., 400., 2.), clip));
        assert!(intersects_clip(rect(180., 0., 2., 400.), clip));
        assert!(intersects_clip(rect(80., 150., 20., 2.), clip));
        assert!(!intersects_clip(rect(1., 150., 98., 2.), clip));
        assert!(!intersects_clip(rect(180., 301., 2., 5.), clip));
    }

    #[test]
    fn r4_native_zoom_text_and_arrows_respect_legibility_thresholds() {
        for zoom in [0.4, 0.5, 0.599, 0.6, 0.749] {
            assert_eq!(title_size(13., zoom), 11.);
            assert!(caption_size(12., zoom) >= 11.);
            assert!(!show_detail(zoom));
            assert_eq!(show_arrowheads(zoom), zoom >= 0.6);
        }
        assert!(show_detail(0.75));
        assert_eq!(caption_size(12., 0.75), 11.);
        assert_eq!(title_size(13., 1.), 13.);
        assert_eq!(caption_size(12., 1.), 12.);
    }

    #[test]
    fn dots_spread_with_zoom_and_are_gone_far_out() {
        for zoom in [0.4, 0.45] {
            assert_eq!(dots(zoom), None);
        }
        let (step, size, left) = dots(1.).unwrap();
        assert_eq!((step, size, left), (24., 2., 1.));
        assert_eq!(dots(2.).unwrap(), (48., 3., 1.));
        let mut shown = 0.;
        for zoom in [0.5, 0.6, 0.7, 0.8] {
            let (step, size, left) = dots(zoom).unwrap();
            assert!((step - 24. * zoom).abs() < 0.001);
            assert!(size >= 1. && step >= size * 8.);
            assert!(left > shown, "dots come back gradually");
            shown = left;
        }
    }

    #[test]
    fn connector_strokes_are_centered_and_keep_long_axis_endpoints() {
        let vertical = connector_quad((12.25, 20.), (12.25, 80.));
        assert_eq!(
            vertical,
            PaintBox {
                x: 11.25,
                y: 20.,
                width: 2.,
                height: 60.,
            }
        );
        assert_eq!(vertical, connector_quad((12.25, 80.), (12.25, 20.)));

        let horizontal = connector_quad((5., 10.75), (35., 10.75));
        assert_eq!(
            horizontal,
            PaintBox {
                x: 5.,
                y: 9.75,
                width: 30.,
                height: 2.,
            }
        );
        let degenerate = connector_quad((1., 4.), (1., 4.));
        assert_eq!(
            degenerate,
            PaintBox {
                x: 0.,
                y: 3.,
                width: 2.,
                height: 2.,
            }
        );
    }

    #[test]
    fn merge_port_is_visible_at_fit_floor_without_moving_its_center() {
        // The existing graph supplies an 8-by-8 logical join; camera Fit and
        // Manual both admit 40%. Keep the stock 1× and 2× boxes unchanged.
        for (zoom, expected) in [(0.4, 6.), (0.75, 6.), (1., 8.), (2., 16.)] {
            let side = 8. * zoom;
            let original = (20. + side / 2., 30. + side / 2.);
            let shown = join_port(20., 30., side, side);
            assert_eq!((shown.width, shown.height), (expected, expected));
            assert!((shown.x + shown.width / 2. - original.0).abs() < 0.001);
            assert!((shown.y + shown.height / 2. - original.1).abs() < 0.001);
            if zoom >= 0.75 {
                assert_eq!((shown.x, shown.y), (20., 30.));
            }
        }
    }
}
