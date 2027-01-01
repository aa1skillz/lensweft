//! Paint geometry for the mounted Flowchart. It operates on device-independent
//! coordinates after zoom; it does not own graph layout or hit targets.

/// From and to, in DIP after zoom.
pub(super) type Line = ((f32, f32), (f32, f32));
/// The tip and the two corners behind it.
pub(super) type ArrowHead = [(f32, f32); 3];

pub(super) const WIRE_DIPS: f32 = 1.5;
const MIN_JOIN_DIPS: f32 = 6.;
pub(super) const CARD_RADIUS: f32 = super::metrics::CARD_RADIUS;

// R4 supported native L1/L2 presentation. Camera extent and hit targets
// never depend on these screen-size choices.
const LEGIBLE_TEXT_DIPS: f32 = 11.;

/// Zooming in makes room, not letters: from here on they keep their size, and
/// the cards have more to show.
const LETTERS: f32 = 1.2;

/// The zoom of what is written on the canvas.
pub(super) fn letters(zoom: f32) -> f32 {
    zoom.min(LETTERS)
}

pub(super) fn title_size(base: f32, zoom: f32) -> f32 {
    if zoom < 0.75 {
        LEGIBLE_TEXT_DIPS
    } else {
        (base * letters(zoom)).max(LEGIBLE_TEXT_DIPS)
    }
}

pub(super) fn caption_size(base: f32, zoom: f32) -> f32 {
    (base * letters(zoom)).max(LEGIBLE_TEXT_DIPS)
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
    // Clears the insertion target, which reaches 6.4 px before the corner at
    // minimum zoom.
    const GAP: f32 = 7.;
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
    let place = if orientation == Horizontal && then_arm && zoom < 0.5 {
        // Between the card and its fork there is no more room than that. The
        // insertion target is under the line then.
        place.right(px(2.))
    } else if orientation == Horizontal || then_arm {
        place.right(px(GAP))
    } else {
        place.left(px(GAP))
    };
    if orientation == Horizontal && then_arm && zoom < 0.5 {
        // The line that comes back from the row above is close by then.
        place.bottom(px(4.))
    } else if orientation == Vertical || then_arm {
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

/// The least size of a target on the canvas.
const TARGET: f32 = 28.;
const RING_DIPS: f32 = 8.;
const PLUS_DIPS: f32 = 24.;
/// How long the outline of a step to come is.
const PREVIEW: f32 = 180.;

/// Where a place for a new step lies, after zoom: on the line while the target
/// fits between two cards. Farther out it stands beside the line. There it
/// reaches a little over both cards, whose middle stays free to press.
pub(super) fn gap_place(
    (x, y, w, h): (f32, f32, f32, f32),
    zoom: f32,
    last: bool,
    orientation: lensweft_editor::Orientation,
) -> PaintBox {
    use lensweft_editor::Orientation::*;
    // The last one keeps room for its words only while it shows them.
    let (width, height) = if last && show_detail(zoom) {
        (w.max(TARGET), h.max(TARGET))
    } else {
        let side = w.min(h).max(TARGET);
        (side, side)
    };
    let (mut x, mut y) = (x + (w - width) / 2., y + (h - height) / 2.);
    let middle = if last {
        crate::graph::Graph::last_middle(orientation)
    } else {
        crate::graph::Graph::MIDDLE
    };
    if middle * zoom < TARGET / 2. {
        match orientation {
            Vertical => x += width / 2. + 2.,
            Horizontal => y += height / 2. + 2.,
        }
    }
    PaintBox {
        x,
        y,
        width,
        height,
    }
}

/// The size of the outline of a step to come, while there is room for one
/// between two cards.
pub(super) fn outline(
    zoom: f32,
    orientation: lensweft_editor::Orientation,
) -> Option<gpui::Size<gpui::Pixels>> {
    use gpui::{px, size};
    let room = crate::graph::Graph::MIDDLE * 2. * zoom;
    let (long, across) = (px(PREVIEW * zoom), px(TARGET.min(room - 6.)));
    (room >= TARGET).then(|| match orientation {
        lensweft_editor::Orientation::Vertical => size(long, across),
        lensweft_editor::Orientation::Horizontal => size(across, long * 0.4),
    })
}

/// A place for a new step: a small ring on the line, and a plus when the
/// pointer or the keyboard is there or something is being dragged. Far out the
/// rings go and only the last place stays, as a plus.
pub(super) fn gap(
    focus: gpui::FocusHandle,
    ink: u32,
    zoom: f32,
    (last, preview): (bool, Option<lensweft_editor::Orientation>),
    theme: super::Theme,
) -> impl gpui::IntoElement {
    use gpui::{Bounds, HitboxBehavior, Styled, canvas, fill, point, px, rgb, size};
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let near = last
                || preview.is_some()
                || hitbox.is_hovered(window)
                || (focus.is_focused(window) && window.last_input_was_keyboard())
                || cx.has_active_drag();
            if !near && !show_detail(zoom) {
                #[cfg(test)]
                record_gap(None);
                return;
            }
            let side = if near { PLUS_DIPS } else { RING_DIPS };
            #[cfg(test)]
            record_gap(Some(side));
            let centered = |w: f32, h: f32| {
                Bounds::new(
                    bounds.center() - point(px(w / 2.), px(h / 2.)),
                    size(px(w), px(h)),
                )
            };
            // The outline of the step that would come here. The line and the
            // cards stay where they are. Farther out there is no room for it
            // between two cards, and the plus alone shows the place.
            if let Some(step) = preview.and_then(|orientation| outline(zoom, orientation)) {
                let origin = bounds.center() - point(step.width / 2., step.height / 2.);
                let quad = gpui::quad(
                    Bounds::new(origin, step),
                    px(super::metrics::CONTROL_RADIUS),
                    rgb(theme.selection),
                    px(1.),
                    rgb(theme.accent),
                    gpui::BorderStyle::Dashed,
                );
                window.paint_quad(quad);
            }
            let outline = if near { theme.control_outline } else { ink };
            // Where a drop would land, the ground of the target itself shows.
            if !(cx.has_active_drag() && hitbox.is_hovered(window)) {
                window.paint_quad(
                    fill(centered(side, side), rgb(theme.node))
                        .corner_radii(px(side / 2.))
                        .border_widths(px(if near { 1. } else { 2. }))
                        .border_color(rgb(outline)),
                );
            }
            if near {
                window.paint_quad(fill(centered(10., 1.5), rgb(theme.ink)));
                window.paint_quad(fill(centered(1.5, 10.), rgb(theme.ink)));
            }
        },
    )
    .absolute()
    // Over the border too: it has to answer the pointer exactly where the
    // button around it asks for a new frame.
    .inset(px(-1.))
}

const DOT_STEP: f32 = 24.;
const DOT_DIPS: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dots {
    /// Screen distance between two dots.
    pub(super) step: f32,
    pub(super) size: f32,
    /// How much is left of every other dot, and of the dots between those.
    pub(super) every_other: f32,
    pub(super) between: f32,
}

/// The dots belong to the canvas, so they spread with zoom. On the way out the
/// dots between go first and the rest follows, before they would run together
/// into a grey ground. That also bounds how many a large window draws.
pub(super) fn dots(zoom: f32) -> Option<Dots> {
    let every_other = ((zoom - 0.45) / 0.2).min(1.);
    (every_other > 0.).then(|| Dots {
        step: DOT_STEP * zoom,
        size: (DOT_DIPS * zoom).clamp(1., 3.),
        every_other,
        between: ((zoom - 0.75) / 0.25).clamp(0., 1.),
    })
}

/// The dots that touch `view`, as places in the endless grid of the canvas.
pub(super) fn dots_in_view(view: f32, origin: f32, dots: Dots) -> std::ops::RangeInclusive<i32> {
    let half = dots.size / 2.;
    let first = ((-origin - half) / dots.step).ceil() as i32;
    let last = ((view - origin + half) / dots.step).floor() as i32;
    first..=last
}

/// A fine dotted ground under the Flowchart. It moves and scales with the
/// steps, and draws only the dots in view, whatever the size of the workflow.
pub(super) fn grid(
    // Where the workflow starts, when it does not follow from the scrolling.
    (scroll, start): (gpui::ScrollHandle, Option<(f32, f32)>),
    extent: (f32, f32),
    // The ends of the view that hold no step: at the right, and below.
    (right, under): (f32, f32),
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
                        (bounds.size.width - gpui::px(right), extent.0, offset.x),
                        (bounds.size.height - gpui::px(under), extent.1, offset.y),
                    ]
                    .map(|(view, extent, offset)| {
                        canvas_origin(view.into(), extent * zoom, offset.into())
                    });
                    let first = start.map_or(first, |(x, y)| [x, y]);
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
pub(super) fn paint_dots(
    bounds: gpui::Bounds<gpui::Pixels>,
    origin: [f32; 2],
    zoom: f32,
    theme: super::Theme,
    window: &mut gpui::Window,
) {
    use gpui::{Bounds, Hsla, fill, point, px, rgb, size};
    let Some(dots) = dots(zoom) else {
        #[cfg(test)]
        record_dots(None);
        return;
    };
    let ink = Hsla::from(rgb(theme.grid));
    let device = window.scale_factor();
    let snap = |at: f32| (at * device).round() / device;
    // GPUI cuts a larger rounded quad into five. At three device pixels nobody
    // can tell a round dot from a square one.
    let radius = if dots.size * device > 3. {
        dots.size / 2.
    } else {
        0.
    };
    #[cfg(test)]
    let mut drawn = 0;
    // One layer, so no dot has to find its place among all the others.
    window.paint_layer(|window| {
        for row in dots_in_view(bounds.size.height.into(), origin[1], dots) {
            for column in dots_in_view(bounds.size.width.into(), origin[0], dots) {
                let left = if row % 2 == 0 && column % 2 == 0 {
                    dots.every_other
                } else {
                    dots.between
                };
                if left <= 0. {
                    continue;
                }
                let at = |origin: f32, place: i32| {
                    px(snap(origin + place as f32 * dots.step - dots.size / 2.))
                };
                let place = bounds.origin + point(at(origin[0], column), at(origin[1], row));
                window.paint_quad(
                    fill(
                        Bounds::new(place, size(px(dots.size), px(dots.size))),
                        ink.opacity(left),
                    )
                    .corner_radii(px(radius)),
                );
                #[cfg(test)]
                {
                    drawn += 1;
                }
            }
        }
    });
    #[cfg(test)]
    record_dots(Some((
        bounds.origin + point(px(origin[0]), px(origin[1])),
        drawn,
    )));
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

/// The colour of a line, and whether the last run passed it by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ink {
    pub(super) color: u32,
    pub(super) passed: bool,
    pub(super) between_rows: bool,
}

impl From<u32> for Ink {
    fn from(color: u32) -> Self {
        Self {
            color,
            passed: false,
            between_rows: false,
        }
    }
}

const DASH: f32 = 4.;

/// The dashes of a line that can be seen. They start where the line starts, so
/// they stay in place while the canvas scrolls.
pub(super) fn dashes(
    wire: gpui::Bounds<gpui::Pixels>,
    clip: gpui::Bounds<gpui::Pixels>,
) -> impl Iterator<Item = gpui::Bounds<gpui::Pixels>> {
    use gpui::{Bounds, point, px, size};
    let down = wire.size.height > wire.size.width;
    let (start, end, from, to) = if down {
        (wire.top(), wire.bottom(), clip.top(), clip.bottom())
    } else {
        (wire.left(), wire.right(), clip.left(), clip.right())
    };
    let step = 2. * DASH;
    let first = (f32::from(from - start) / step).floor().max(0.) as usize;
    (first..)
        .map(move |at| start + px(at as f32 * step))
        .take_while(move |at| *at < end && *at <= to)
        .map(move |at| {
            let long = px(DASH).min(end - at);
            if down {
                Bounds::new(point(wire.left(), at), size(wire.size.width, long))
            } else {
                Bounds::new(point(at, wire.top()), size(long, wire.size.height))
            }
        })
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
    pub(super) built: usize,
    pub(super) total: usize,
    pub(super) submitted: usize,
}

#[cfg(test)]
thread_local! {
    static LAST_PAINT: std::cell::Cell<PaintCounts> = const { std::cell::Cell::new(PaintCounts { total: 0, submitted: 0, built:0 }) };
}

#[cfg(test)]
type PaintedDots = Option<(gpui::Point<gpui::Pixels>, usize)>;

#[cfg(test)]
thread_local! {
    static LAST_DOTS: std::cell::Cell<PaintedDots> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    static GAPS: std::cell::RefCell<Vec<Option<f32>>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn record_gap(side: Option<f32>) {
    GAPS.with_borrow_mut(|gaps| gaps.push(side));
}

/// What was drawn in each gap since the last call, in reading order.
#[cfg(test)]
pub(super) fn take_gaps() -> Vec<Option<f32>> {
    GAPS.take()
}

#[cfg(test)]
fn record_dots(dots: PaintedDots) {
    LAST_DOTS.set(dots);
}

/// Where the dots started on the last draw, and how many there were.
#[cfg(test)]
pub(super) fn last_dots() -> PaintedDots {
    LAST_DOTS.get()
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
        let full = dots(1.).unwrap();
        assert_eq!((full.step, full.size), (24., 2.));
        assert_eq!((full.every_other, full.between), (1., 1.));
        assert_eq!(dots(2.).unwrap().step, 48.);
        // The dots between are gone before the rest starts to go.
        let near = dots(0.75).unwrap();
        assert_eq!((near.every_other, near.between), (1., 0.));
        let far = dots(0.5).unwrap();
        assert!(far.every_other > 0. && far.every_other < 0.5);
    }

    #[test]
    fn dots_in_view_follow_the_canvas_and_stay_bounded() {
        let near = dots(1.).unwrap();
        assert_eq!(dots_in_view(100., 0., near), 0..=4);
        assert_eq!(dots_in_view(100., -48., near), 2..=6);
        assert_eq!(dots_in_view(100., 30., near), -1..=2);
        // A workflow far to the left draws no more than one at the start.
        assert_eq!(dots_in_view(100., -48_000., near), 2000..=2004);
        for zoom in (45..=200).map(|percent| percent as f32 / 100.) {
            let Some(dots) = dots(zoom) else { continue };
            let count = |view| dots_in_view(view, 0., dots).count();
            let all = count(2560.) * count(1340.);
            let drawn = if dots.between > 0. {
                all
            } else {
                all / 4 + 200
            };
            assert!(drawn < 12_000, "{drawn} dots at {zoom}");
        }
    }

    #[test]
    fn dashes_stay_in_place_and_only_the_visible_ones_are_drawn() {
        use gpui::{Bounds, point, px, size};
        let wire = Bounds::new(point(px(10.), px(20.)), size(px(2.), px(100_000.)));
        let seen = |top: f32| {
            let clip = Bounds::new(point(px(0.), px(top)), size(px(500.), px(400.)));
            dashes(wire, clip).collect::<Vec<_>>()
        };
        let first = seen(0.);
        assert_eq!(first[0].origin, wire.origin);
        assert_eq!(first[1].top() - first[0].bottom(), px(DASH));
        let later = seen(200.);
        assert!(first.contains(&later[0]));
        assert!(later.len() < 60, "{}", later.len());
        // The last one ends with the line.
        let short = Bounds::new(point(px(0.), px(0.)), size(px(10.), px(2.)));
        let clip = Bounds::new(point(px(-5.), px(-5.)), size(px(50.), px(50.)));
        let last = dashes(short, clip).last().unwrap();
        assert_eq!(last.right(), px(10.));
        assert_eq!(last.size.height, px(2.));
    }

    #[test]
    fn connector_strokes_are_centered_and_keep_long_axis_endpoints() {
        let vertical = connector_quad((12.25, 20.), (12.25, 80.));
        assert_eq!(
            vertical,
            PaintBox {
                x: 11.5,
                y: 20.,
                width: 1.5,
                height: 60.,
            }
        );
        assert_eq!(vertical, connector_quad((12.25, 80.), (12.25, 20.)));

        let horizontal = connector_quad((5., 10.75), (35., 10.75));
        assert_eq!(
            horizontal,
            PaintBox {
                x: 5.,
                y: 10.,
                width: 30.,
                height: 1.5,
            }
        );
        let degenerate = connector_quad((1., 4.), (1., 4.));
        assert_eq!(
            degenerate,
            PaintBox {
                x: 0.25,
                y: 3.25,
                width: 1.5,
                height: 1.5,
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
