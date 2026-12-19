//! Physical insertion marker preview for already-authored gaps. This does not
//! activate a target; the host retains live identity and commands.
use crate::insertion_geometry::{GapAnchor, GapGeometry};
use crate::metrics::Grid;
use crate::{Edge, Layout, PlacedNode, Point, Rect, Scope};
use std::collections::BTreeMap;
use std::ptr;

/// The incumbent Studio reserves 24 DIP for a Flowchart gap; smaller live
/// apertures use the canonical Steps insertion affordance instead.
pub const MIN_GAP_HIT_DIP: f64 = 24.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HiddenGap {
    InvalidViewport,
    ForeignGeometry,
    InsufficientRoom,
}

/// World coordinates in the exact borrowed projection. Optical placement is
/// not a clickable Editor target until the host validates the existing DraftPin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapMarker {
    pub world: Rect,
}

#[derive(Clone, Copy)]
enum ObstacleOwner<'a> {
    Node(&'a PlacedNode),
    Segment(&'a Edge, usize),
    Other,
}
#[derive(Clone, Copy)]
struct Obstacle<'a> {
    owner: ObstacleOwner<'a>,
    bounds: Rect,
}

/// Painted heading ink measured on this exact scope, in graph-world coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasuredScopeHeading<'a> {
    pub scope: &'a Scope,
    pub ink: Rect,
}
pub struct PreviewGapSpace<'a> {
    layout: &'a Layout,
    grid: Grid,
    obstacles: Vec<Obstacle<'a>>,
    nodes: BTreeMap<&'a str, &'a PlacedNode>,
    wires: BTreeMap<&'a str, &'a Edge>,
}

fn finite_box(r: Rect) -> bool {
    [r.x, r.y, r.w, r.h, r.x + r.w, r.y + r.h]
        .into_iter()
        .all(f64::is_finite)
        && r.w >= 0.
        && r.h >= 0.
}
fn segment(a: Point, b: Point) -> Rect {
    Rect {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        w: (a.x - b.x).abs(),
        h: (a.y - b.y).abs(),
    }
}
fn contains(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.x + outer.w >= inner.x + inner.w
        && outer.y + outer.h >= inner.y + inner.h
}
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = (
        (a.x + a.w).min(b.x + b.w) - x,
        (a.y + a.h).min(b.y + b.h) - y,
    );
    (w > 0. && h > 0.).then_some(Rect { x, y, w, h })
}
fn square(x: f64, y: f64, h: f64) -> Rect {
    Rect {
        x: x - h,
        y: y - h,
        w: 2. * h,
        h: 2. * h,
    }
}
fn padded(r: Rect, p: f64) -> Rect {
    Rect {
        x: r.x - p,
        y: r.y - p,
        w: r.w + 2. * p,
        h: r.h + 2. * p,
    }
}

#[derive(Clone, Copy)]
struct Along {
    /// True for a horizontal wire.
    horizontal: bool,
    cross: f64,
}
impl Along {
    fn axes(self, r: Rect) -> (f64, f64, f64, f64) {
        if self.horizontal {
            (r.x, r.x + r.w, r.y, r.y + r.h)
        } else {
            (r.y, r.y + r.h, r.x, r.x + r.w)
        }
    }
    fn rect(self, lo: f64, hi: f64, h: f64) -> Rect {
        if self.horizontal {
            Rect {
                x: lo,
                y: self.cross - h,
                w: hi - lo,
                h: 2. * h,
            }
        } else {
            Rect {
                x: self.cross - h,
                y: lo,
                w: 2. * h,
                h: hi - lo,
            }
        }
    }
    fn marker(self, at: f64, h: f64) -> Rect {
        if self.horizontal {
            square(at, self.cross, h)
        } else {
            square(self.cross, at, h)
        }
    }
}

impl<'a> PreviewGapSpace<'a> {
    /// Use an already-built projection. Creating this index does not remeasure
    /// any text or change state; callers may reuse it across the visible gaps.
    pub fn new(layout: &'a Layout) -> Self {
        Self::with_measured_scope_headings(layout, &[])
    }

    /// Reserve only known actual heading ink plus the scope outline. For each
    /// unmeasured or untrusted scope, keep the baseline full-area reservation.
    pub fn with_measured_scope_headings(
        layout: &'a Layout,
        headings: &[MeasuredScopeHeading<'a>],
    ) -> Self {
        let mut measured = BTreeMap::new();
        for heading in headings {
            measured
                .entry(heading.scope.id.as_str())
                .and_modify(|value| *value = None)
                .or_insert(Some(*heading));
        }
        let mut obstacles = Vec::new();
        let mut nodes = BTreeMap::new();
        let mut wires = BTreeMap::new();
        for n in &layout.nodes {
            nodes.insert(n.id.as_str(), n);
            obstacles.push(Obstacle {
                owner: ObstacleOwner::Node(n),
                bounds: n.bounds,
            });
        }
        for edge in &layout.edges {
            wires.insert(edge.id.as_str(), edge);
            for (idx, points) in edge.points.windows(2).enumerate() {
                obstacles.push(Obstacle {
                    owner: ObstacleOwner::Segment(edge, idx),
                    bounds: segment(points[0], points[1]),
                });
            }
            if let Some(boxed) = edge.label_box {
                obstacles.push(Obstacle {
                    owner: ObstacleOwner::Other,
                    bounds: boxed,
                });
            }
        }
        for scope in &layout.scopes {
            let heading = measured
                .get(scope.id.as_str())
                .copied()
                .flatten()
                .filter(|h| {
                    ptr::eq(h.scope, scope)
                        && finite_box(h.ink)
                        && h.ink.w > 0.
                        && h.ink.h > 0.
                        && contains(scope.bounds, h.ink)
                });
            if let Some(heading) = heading {
                let r = scope.bounds;
                // Preserve the real outline even when the heading measurement
                // allows the rest of the interior to be used for a marker.
                for occupied in [
                    heading.ink,
                    Rect { h: 0., ..r },
                    Rect {
                        y: r.y + r.h,
                        h: 0.,
                        ..r
                    },
                    Rect { w: 0., ..r },
                    Rect {
                        x: r.x + r.w,
                        w: 0.,
                        ..r
                    },
                ] {
                    obstacles.push(Obstacle {
                        owner: ObstacleOwner::Other,
                        bounds: occupied,
                    });
                }
            } else {
                obstacles.push(Obstacle {
                    owner: ObstacleOwner::Other,
                    bounds: scope.bounds,
                });
            }
        }
        let grid = Grid::new(obstacles.iter().map(|o| o.bounds));
        Self {
            layout,
            grid,
            obstacles,
            nodes,
            wires,
        }
    }

    /// Compute a 24-DIP marker only when it fits the actual visible graph-world
    /// aperture without covering text, a node, or any other connector. Unknown
    /// or retired geometry is not reinterpreted as a current gap.
    pub fn marker(
        &self,
        gap: &GapAnchor<'_, '_>,
        aperture: Rect,
        zoom: f64,
    ) -> Result<GapMarker, HiddenGap> {
        let canvas = Rect {
            x: 0.,
            y: 0.,
            w: self.layout.size.w,
            h: self.layout.size.h,
        };
        let h = MIN_GAP_HIT_DIP / (2. * zoom);
        let clearance = 1. / zoom;
        if !finite_box(canvas)
            || !finite_box(aperture)
            || aperture.w <= 0.
            || aperture.h <= 0.
            || !h.is_finite()
            || !clearance.is_finite()
            || zoom <= 0.
            || !zoom.is_finite()
            || h <= 0.
            || clearance <= 0.
        {
            return Err(HiddenGap::InvalidViewport);
        }
        let clip = intersect(canvas, aperture).ok_or(HiddenGap::InsufficientRoom)?;
        let world = match gap.geometry {
            GapGeometry::Connector(wire) => {
                if !self
                    .wires
                    .get(wire.id.as_str())
                    .is_some_and(|current| ptr::eq(*current, wire))
                {
                    return Err(HiddenGap::ForeignGeometry);
                }
                self.wire_marker(wire, clip, h, clearance)
            }
            GapGeometry::EmptyBranch(marker) => {
                if !self
                    .nodes
                    .get(marker.id.as_str())
                    .is_some_and(|current| ptr::eq(*current, marker))
                {
                    return Err(HiddenGap::ForeignGeometry);
                }
                self.empty_marker(marker, clip, h, clearance)
            }
        }
        .ok_or(HiddenGap::InsufficientRoom)?;
        Ok(GapMarker { world })
    }

    fn empty_marker(&self, node: &PlacedNode, clip: Rect, h: f64, gap: f64) -> Option<Rect> {
        let r = node.bounds;
        let chosen = square(r.x + r.w / 2., r.y + r.h / 2., h);
        if !contains(clip, chosen) || !contains(r, chosen) {
            return None;
        }
        let safe = padded(chosen, gap);
        for i in self.grid.query(safe) {
            let o = self.obstacles[i];
            if matches!(o.owner,ObstacleOwner::Node(n) if ptr::eq(n,node)) {
                continue;
            }
            // Include zero-width/height wire geometry in the adjacency test.
            let r = o.bounds;
            if safe.x < r.x + r.w
                && r.x < safe.x + safe.w
                && safe.y < r.y + r.h
                && r.y < safe.y + safe.h
            {
                return None;
            }
        }
        Some(chosen)
    }

    fn wire_marker(&self, wire: &Edge, clip: Rect, h: f64, gap: f64) -> Option<Rect> {
        let mut best = None::<(f64, Rect)>;
        for (idx, w) in wire.points.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let axis = if a.y == b.y && a.x != b.x {
                Along {
                    horizontal: true,
                    cross: a.y,
                }
            } else if a.x == b.x && a.y != b.y {
                Along {
                    horizontal: false,
                    cross: a.x,
                }
            } else {
                continue;
            };
            let (s0, s1, _, _) = axis.axes(segment(a, b));
            let (v0, v1, c0, c1) = axis.axes(clip);
            if axis.cross - h < c0 || axis.cross + h > c1 {
                continue;
            }
            let (lo, hi) = (s0.max(v0) + h, s1.min(v1) - h);
            if lo > hi {
                continue;
            }
            let extra = h + gap;
            let band = axis.rect(lo - extra, hi + extra, extra);
            let mut blocks = Vec::new();
            for i in self.grid.query(band) {
                let o = self.obstacles[i];
                if matches!(o.owner,ObstacleOwner::Segment(e,j) if ptr::eq(e,wire)&&j==idx) {
                    continue;
                }
                let (l, u, c, d) = axis.axes(o.bounds);
                if c < axis.cross + extra && axis.cross - extra < d {
                    blocks.push((l - extra, u + extra));
                }
            }
            blocks.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let mut next = lo;
            let mut candidate = |first: f64, last: f64| {
                let weight = last - first;
                if first <= last && best.is_none_or(|(old, _)| weight > old) {
                    best = Some((weight, axis.marker(first + weight / 2., h)));
                }
            };
            for (blocked_low, blocked_high) in blocks {
                if blocked_high <= next {
                    continue;
                }
                if blocked_low >= hi {
                    break;
                }
                candidate(next, blocked_low);
                next = next.max(blocked_high);
                if next > hi {
                    break;
                }
            }
            candidate(next, hi);
        }
        best.map(|(_, r)| r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insertion_geometry::{IfArm, authored_insertion_geometry};
    use crate::{Density, Direction, Kind, LayoutOpts, OracleText, Step, layout};

    fn action(id: &str) -> Step {
        Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        }
    }
    fn viewport(view: &Layout) -> Rect {
        Rect {
            x: 0.,
            y: 0.,
            w: view.size.w,
            h: view.size.h,
        }
    }

    #[test]
    fn measured_twenty_four_dip_gap_needs_entire_aperture_and_adequate_zoom() {
        let ast = [action("a"), action("b")];
        for dir in [Direction::TopToBottom, Direction::LeftToRight] {
            let course = LayoutOpts {
                dir,
                density: Density::Normal,
                ..LayoutOpts::default()
            };
            let view = layout(&ast, &course, &OracleText);
            let before = view.clone();
            let existing = authored_insertion_geometry(&ast, &view).unwrap();
            let between = existing
                .iter()
                .find(|g| g.left == Some("a") && g.right == Some("b"))
                .unwrap();
            let painter = PreviewGapSpace::new(&view);
            let anchor = painter.marker(between, viewport(&view), 1.).unwrap().world;
            assert_eq!((anchor.w, anchor.h), (24., 24.));
            assert_eq!(
                painter.marker(between, anchor, 1.),
                Ok(GapMarker { world: anchor })
            );
            assert!(contains(viewport(&view), anchor));
            let clipped = if dir == Direction::TopToBottom {
                Rect { h: 12., ..anchor }
            } else {
                Rect { w: 12., ..anchor }
            };
            assert_eq!(
                painter.marker(between, clipped, 1.),
                Err(HiddenGap::InsufficientRoom)
            );
            assert_eq!(
                painter.marker(between, viewport(&view), 0.6),
                Err(HiddenGap::InsufficientRoom)
            );
            let compact = layout(
                &ast,
                &LayoutOpts {
                    density: Density::Compact,
                    ..course
                },
                &OracleText,
            );
            let current = authored_insertion_geometry(&ast, &compact).unwrap();
            assert_eq!(
                PreviewGapSpace::new(&compact).marker(&current[1], viewport(&compact), 1.),
                Err(HiddenGap::InsufficientRoom)
            );
            assert!(
                PreviewGapSpace::new(&compact)
                    .marker(&current[1], viewport(&compact), 1.5)
                    .is_ok()
            );
            assert_eq!(view, before);
        }
    }

    #[test]
    fn actual_empty_else_has_a_marker_only_when_true_placeholder_can_fit() {
        let ast = [Step {
            id: "check".into(),
            label: "Check".into(),
            kind: Kind::If {
                then_body: vec![action("continue_here")],
                else_body: vec![],
            },
        }];
        for dir in [Direction::TopToBottom, Direction::LeftToRight] {
            let opts = LayoutOpts {
                dir,
                ..LayoutOpts::default()
            };
            let view = layout(&ast, &opts, &OracleText);
            let candidates = authored_insertion_geometry(&ast, &view).unwrap();
            let empty = candidates
                .iter()
                .find(|g| g.scope.last().is_some_and(|b| b.arm == IfArm::Else))
                .unwrap();
            let GapGeometry::EmptyBranch(node) = empty.geometry else {
                panic!("actual empty branch missing");
            };
            let painter = PreviewGapSpace::new(&view);
            let hit = painter.marker(empty, viewport(&view), 1.25).unwrap().world;
            assert!(contains(node.bounds, hit));
            assert!((hit.w * 1.25 - 24.).abs() < 1e-9 && (hit.h * 1.25 - 24.).abs() < 1e-9);
            assert_eq!(
                painter.marker(empty, viewport(&view), 0.6),
                Err(HiddenGap::InsufficientRoom)
            );
        }
    }

    #[test]
    fn crossing_wire_refuses_ambiguous_marker_and_same_value_foreign_layout_is_rejected() {
        let ast = [action("a"), action("b")];
        let mut crowded = layout(&ast, &LayoutOpts::default(), &OracleText);
        {
            let original = authored_insertion_geometry(&ast, &crowded).unwrap();
            let clone = crowded.clone();
            let old = &original[1];
            assert_eq!(
                PreviewGapSpace::new(&clone).marker(old, viewport(&clone), 1.),
                Err(HiddenGap::ForeignGeometry)
            );
            assert_eq!(
                PreviewGapSpace::new(&crowded).marker(old, viewport(&crowded), f64::NAN),
                Err(HiddenGap::InvalidViewport)
            );
        }
        let candidate = crowded
            .edges
            .iter()
            .find(|e| e.from == "a" && e.to == "b")
            .unwrap();
        let at = Point {
            x: candidate.points[0].x,
            y: (candidate.points[0].y + candidate.points[1].y) / 2.,
        };
        // Executable conservative negative: an unrelated preview wire crossing
        // the only safe-sized placement strip is never mistaken for this slot.
        crowded.edges.push(Edge {
            id: "disjoint".into(),
            from: "elsewhere".into(),
            to: "other".into(),
            kind: "seq",
            label: None,
            label_box: None,
            points: vec![
                Point {
                    x: at.x - 35.,
                    y: at.y,
                },
                Point {
                    x: at.x + 35.,
                    y: at.y,
                },
            ],
        });
        let now = authored_insertion_geometry(&ast, &crowded).unwrap();
        assert_eq!(
            PreviewGapSpace::new(&crowded).marker(&now[1], viewport(&crowded), 1.),
            Err(HiddenGap::InsufficientRoom)
        );
    }
}

#[cfg(test)]
mod heading_tests {
    use super::*;
    use crate::insertion_geometry::authored_insertion_geometry;
    use crate::{Direction, Kind, LayoutOpts, OracleText, Step, layout};
    fn body() -> [Step; 1] {
        let action = |id: &str| Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        };
        [Step {
            id: "check".into(),
            label: "Check".into(),
            kind: Kind::If {
                then_body: vec![action("a"), action("b")],
                else_body: vec![action("c"), action("d")],
            },
        }]
    }
    fn viewport(view: &Layout) -> Rect {
        Rect {
            x: 0.,
            y: 0.,
            w: view.size.w,
            h: view.size.h,
        }
    }
    fn fixture_heading(view: &Layout, scope: &Scope) -> Rect {
        // Conservative injected measurement includes the exact reserved strip
        // from structured placement. This is not a native measurement claim.
        let spacing = view.density.spacing();
        Rect {
            h: spacing.pad + spacing.lbl + 6.,
            ..scope.bounds
        }
    }

    #[test]
    fn measured_heading_frees_only_its_own_branch_in_both_axes() {
        let ast = body();
        for dir in [Direction::TopToBottom, Direction::LeftToRight] {
            let view = layout(
                &ast,
                &LayoutOpts {
                    dir,
                    hierarchical: true,
                    ..LayoutOpts::default()
                },
                &OracleText,
            );
            let before = view.clone();
            let scope = view
                .scopes
                .iter()
                .find(|s| s.id == "scope:check:then")
                .unwrap();
            let ink = fixture_heading(&view, scope);
            let gaps = authored_insertion_geometry(&ast, &view).unwrap();
            let left = gaps
                .iter()
                .find(|g| g.left == Some("a") && g.right == Some("b"))
                .unwrap();
            let right = gaps
                .iter()
                .find(|g| g.left == Some("c") && g.right == Some("d"))
                .unwrap();
            let old = PreviewGapSpace::new(&view);
            assert_eq!(
                old.marker(left, viewport(&view), 1.),
                Err(HiddenGap::InsufficientRoom)
            );
            assert_eq!(
                old.marker(right, viewport(&view), 1.),
                Err(HiddenGap::InsufficientRoom)
            );
            let now = PreviewGapSpace::with_measured_scope_headings(
                &view,
                &[MeasuredScopeHeading { scope, ink }],
            );
            let marker = now.marker(left, viewport(&view), 1.).unwrap().world;
            assert!(contains(scope.bounds, marker));
            assert!(intersect(ink, marker).is_none());
            assert_eq!((marker.w, marker.h), (24., 24.));
            assert_eq!(
                now.marker(right, viewport(&view), 1.),
                Err(HiddenGap::InsufficientRoom)
            );
            assert_eq!(view, before);
        }
    }

    #[test]
    fn obscuring_ink_or_inadmissible_measurements_cannot_create_marker() {
        let ast = body();
        let view = layout(
            &ast,
            &LayoutOpts {
                hierarchical: true,
                ..LayoutOpts::default()
            },
            &OracleText,
        );
        let retired = view.clone();
        let scope = view
            .scopes
            .iter()
            .find(|s| s.id == "scope:check:then")
            .unwrap();
        let stale = retired.scopes.iter().find(|s| s.id == scope.id).unwrap();
        let current = MeasuredScopeHeading {
            scope,
            ink: fixture_heading(&view, scope),
        };
        let gaps = authored_insertion_geometry(&ast, &view).unwrap();
        let gap = gaps
            .iter()
            .find(|g| g.left == Some("a") && g.right == Some("b"))
            .unwrap();
        let prior = PreviewGapSpace::with_measured_scope_headings(&view, &[current])
            .marker(gap, viewport(&view), 1.)
            .unwrap()
            .world;
        let covered = MeasuredScopeHeading {
            ink: prior,
            ..current
        };
        let nan = MeasuredScopeHeading {
            ink: Rect {
                x: f64::NAN,
                ..current.ink
            },
            ..current
        };
        let outside = MeasuredScopeHeading {
            ink: Rect {
                y: scope.bounds.y - 1.,
                ..current.ink
            },
            ..current
        };
        let old = MeasuredScopeHeading {
            scope: stale,
            ..current
        };
        for headers in [
            vec![covered],
            vec![nan],
            vec![outside],
            vec![old],
            vec![current, current],
        ] {
            assert_eq!(
                PreviewGapSpace::with_measured_scope_headings(&view, &headers).marker(
                    gap,
                    viewport(&view),
                    1.
                ),
                Err(HiddenGap::InsufficientRoom)
            );
        }
    }
}
