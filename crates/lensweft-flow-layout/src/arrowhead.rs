//! Read-only arrow geometry from the routed terminal segment, not the canvas orientation.
use crate::{Edge, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowDirection {
    Right,
    Down,
    Left,
    Up,
}

/// Coordinates share the routed edge's units. A renderer owns the actual style,
/// paint and hit behavior; this projection does not mutate the route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalArrow {
    pub direction: ArrowDirection,
    pub tip: Point,
    pub base_left: Point,
    pub base_right: Point,
}

fn finite(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

/// Place a triangle on the last nonempty orthogonal segment. Ignore repeated
/// terminal points. Refuse short, diagonal, invalid or absent terminal geometry
/// rather than point in a guessed direction or cross the previous elbow.
pub fn terminal_arrow(edge: &Edge, depth: f64, half_width: f64) -> Option<TerminalArrow> {
    if !(depth.is_finite() && depth > 0. && half_width.is_finite() && half_width > 0.) {
        return None;
    }
    let (&tip, points) = edge.points.split_last()?;
    if !finite(tip) {
        return None;
    }
    let from = *points.iter().rev().find(|point| **point != tip)?;
    if !finite(from) {
        return None;
    }
    let distance = Point {
        x: tip.x - from.x,
        y: tip.y - from.y,
    };
    if !finite(distance) {
        return None;
    }
    let (direction, x, y, length) = match (distance.x, distance.y) {
        (0., y) if y > 0. => (ArrowDirection::Down, 0., 1., y),
        (0., y) if y < 0. => (ArrowDirection::Up, 0., -1., -y),
        (x, 0.) if x > 0. => (ArrowDirection::Right, 1., 0., x),
        (x, 0.) if x < 0. => (ArrowDirection::Left, -1., 0., -x),
        _ => return None,
    };
    if depth > length {
        return None;
    }
    let base = Point {
        x: tip.x - x * depth,
        y: tip.y - y * depth,
    };
    // Axes are world pixels (positive down). A direction's left normal is (y, -x).
    let base_left = Point {
        x: base.x + y * half_width,
        y: base.y - x * half_width,
    };
    let base_right = Point {
        x: base.x - y * half_width,
        y: base.y + x * half_width,
    };
    (base != tip && base_left != base_right && finite(base_left) && finite(base_right)).then_some(
        TerminalArrow {
            direction,
            tip,
            base_left,
            base_right,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, Kind, LayoutOpts, OracleText, Step, layout};

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn edge(points: &[Point]) -> Edge {
        Edge {
            id: "e".into(),
            from: "from".into(),
            to: "to".into(),
            kind: "seq",
            label: None,
            points: points.to_vec(),
            label_box: None,
        }
    }

    #[test]
    fn all_four_terminal_approaches_use_the_last_nonempty_segment() {
        for (start, expected, left, right) in [
            (p(5., 20.), ArrowDirection::Right, p(15., 17.), p(15., 23.)),
            (p(20., 5.), ArrowDirection::Down, p(23., 15.), p(17., 15.)),
            (p(35., 20.), ArrowDirection::Left, p(25., 23.), p(25., 17.)),
            (p(20., 35.), ArrowDirection::Up, p(17., 25.), p(23., 25.)),
        ] {
            let tip = p(20., 20.);
            let wire = edge(&[p(0., 0.), start, tip, tip, tip]);
            let before = wire.clone();
            assert_eq!(
                terminal_arrow(&wire, 5., 3.),
                Some(TerminalArrow {
                    direction: expected,
                    tip,
                    base_left: left,
                    base_right: right,
                })
            );
            assert_eq!(wire, before);
        }
    }

    #[test]
    fn actual_orthogonal_loop_and_exit_arrows_transpose_with_the_route() {
        // Loop directions are supported by the pure geometry oracle, not a host execution claim.
        let ast = [Step {
            id: "control".into(),
            label: "While check".into(),
            kind: Kind::While(vec![Step {
                id: "review".into(),
                label: "Review".into(),
                kind: Kind::Action,
            }]),
        }];
        for (dir, back, out) in [
            (
                Direction::TopToBottom,
                ArrowDirection::Right,
                ArrowDirection::Left,
            ),
            (
                Direction::LeftToRight,
                ArrowDirection::Down,
                ArrowDirection::Up,
            ),
        ] {
            let placed = layout(
                &ast,
                &LayoutOpts {
                    dir,
                    ..LayoutOpts::default()
                },
                &OracleText,
            );
            let before = placed.clone();
            for (kind, expected) in [("loop", back), ("exit", out)] {
                let wire = placed.edges.iter().find(|edge| edge.kind == kind).unwrap();
                let arrow = terminal_arrow(wire, 5., 3.).unwrap();
                assert_eq!(arrow.direction, expected);
                assert_eq!(Some(&arrow.tip), wire.points.last());
            }
            assert_eq!(placed, before);
        }
    }

    #[test]
    fn rejects_degenerate_short_and_nonorthogonal_tail_without_guessing() {
        let a = p(0., 0.);
        let b = p(0., 10.);
        for points in [
            vec![],
            vec![a],
            vec![b, b],
            vec![a, b, p(1., 11.)],
            vec![a, b, p(0., 12.)],
            vec![a, p(f64::NAN, 0.), b],
            vec![a, p(0., f64::INFINITY)],
            vec![p(-f64::MAX, 0.), p(f64::MAX, 0.)],
        ] {
            assert_eq!(terminal_arrow(&edge(&points), 5., 3.), None);
        }
        let wire = edge(&[a, b]);
        assert_eq!(terminal_arrow(&wire, 0., 3.), None);
        assert_eq!(terminal_arrow(&wire, 5., f64::NAN), None);
        assert_eq!(terminal_arrow(&wire, 5., -3.), None);
        assert_eq!(terminal_arrow(&wire, 10., 3.).unwrap().base_left, p(3., 0.));
    }
}
