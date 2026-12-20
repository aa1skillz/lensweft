//! Paint geometry for the mounted Flowchart. It operates on device-independent
//! coordinates after zoom; it does not own graph layout or hit targets.

const WIRE_DIPS: f32 = 2.;
const MIN_JOIN_DIPS: f32 = 6.;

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

#[cfg(test)]
mod tests {
    use super::*;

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
