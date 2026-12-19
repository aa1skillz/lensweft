//! Geometric quality metrics for the exact structured layout projection.
//! Sweep queries use a bounded spatial hash, then the oracle's exact predicates.

use super::preview_issues::{MAX_PREVIEW_ISSUES, PreviewIssue, PreviewIssues};
use super::{Layout, Point, Rect, Role, Size};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewMetrics {
    pub fit_zoom: f64,
    pub scroll_axes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub nodes: usize,
    pub edges: usize,
    pub overlaps: usize,
    pub crossings: usize,
    pub edge_node: usize,
    pub label_collisions: usize,
    pub bends: usize,
    pub edge_length: f64,
    pub non_orthogonal: usize,
    pub size: Size,
    pub area: f64,
    pub aspect: f64,
    pub view: Option<ViewMetrics>,
}

const CELL: f64 = 128.;
const CELL_BUDGET: i64 = 4096;

struct Span {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}
impl Span {
    fn of(r: Rect) -> Option<Self> {
        fn index(value: f64) -> Option<i32> {
            let q = (value / CELL).floor();
            (q.is_finite() && q >= f64::from(i32::MIN) && q <= f64::from(i32::MAX))
                .then_some(q as i32)
        }
        let (x0, y0, x1, y1) = (
            index(r.x)?,
            index(r.y)?,
            index(r.x + r.w)?,
            index(r.y + r.h)?,
        );
        let w = i64::from(x1) - i64::from(x0) + 1;
        let h = i64::from(y1) - i64::from(y0) + 1;
        (w > 0 && h > 0 && w <= CELL_BUDGET && h <= CELL_BUDGET && w * h <= CELL_BUDGET)
            .then_some(Self { x0, y0, x1, y1 })
    }
    fn cells(self) -> impl Iterator<Item = (i32, i32)> {
        (self.x0..=self.x1).flat_map(move |x| (self.y0..=self.y1).map(move |y| (x, y)))
    }
}

pub(crate) struct Grid {
    cells: BTreeMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
    len: usize,
}
impl Grid {
    pub(crate) fn new(rects: impl Iterator<Item = Rect>) -> Self {
        let mut grid = Self {
            cells: BTreeMap::new(),
            large: Vec::new(),
            len: 0,
        };
        for (i, rect) in rects.enumerate() {
            grid.len = i + 1;
            if let Some(span) = Span::of(rect) {
                for cell in span.cells() {
                    grid.cells.entry(cell).or_default().push(i);
                }
            } else {
                grid.large.push(i);
            }
        }
        grid
    }
    pub(crate) fn query(&self, bounds: Rect) -> Vec<usize> {
        let Some(span) = Span::of(bounds) else {
            return (0..self.len).collect();
        };
        let mut candidates = self.large.clone();
        for cell in span.cells() {
            if let Some(contents) = self.cells.get(&cell) {
                candidates.extend(contents.iter().copied());
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates
    }
}

#[derive(Clone, Copy)]
struct Segment {
    edge: usize,
    a: Point,
    b: Point,
}
impl Segment {
    fn h(self) -> bool {
        self.a.y == self.b.y
    }
    fn v(self) -> bool {
        self.a.x == self.b.x
    }
    fn diag(self) -> bool {
        !self.h() && !self.v()
    }
    fn bounds(self) -> Rect {
        Rect {
            x: self.a.x.min(self.b.x),
            y: self.a.y.min(self.b.y),
            w: (self.a.x - self.b.x).abs(),
            h: (self.a.y - self.b.y).abs(),
        }
    }
    fn crosses(self, b: Self) -> bool {
        if self.edge == b.edge {
            return false;
        }
        if self.diag() || b.diag() {
            let d = |a: Point, b: Point, c: Point| {
                (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
            };
            let opposite = |x, y| (x > 0. && y < 0.) || (x < 0. && y > 0.);
            return opposite(d(b.a, b.b, self.a), d(b.a, b.b, self.b))
                && opposite(d(self.a, self.b, b.a), d(self.a, self.b, b.b));
        }
        let (h, v) = if self.h() && b.v() {
            (self, b)
        } else if b.h() && self.v() {
            (b, self)
        } else {
            return false;
        };
        let (hr, vr) = (h.bounds(), v.bounds());
        v.a.x > hr.x + 0.5
            && v.a.x < hr.x + hr.w - 0.5
            && h.a.y > vr.y + 0.5
            && h.a.y < vr.y + vr.h - 0.5
    }
    fn intersects_node(self, r: Rect) -> bool {
        let (x0, y0, x1, y1) = (r.x + 1., r.y + 1., r.x + r.w - 1., r.y + r.h - 1.);
        let (a, b) = (self.a, self.b);
        if a.x.max(b.x) <= x0 || a.x.min(b.x) >= x1 || a.y.max(b.y) <= y0 || a.y.min(b.y) >= y1 {
            return false;
        }
        if !self.diag() {
            return true;
        }
        // Liang–Barsky against the same one-DIP-inset node interior.
        let (mut t0, mut t1) = (0., 1.);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        for (p, q) in [
            (-dx, a.x - x0),
            (dx, x1 - a.x),
            (-dy, a.y - y0),
            (dy, y1 - a.y),
        ] {
            if p == 0. {
                if q < 0. {
                    return false;
                }
                continue;
            }
            let t = q / p;
            if p < 0. {
                if t > t1 {
                    return false;
                }
                if t > t0 {
                    t0 = t;
                }
            } else {
                if t < t0 {
                    return false;
                }
                if t < t1 {
                    t1 = t;
                }
            }
        }
        t0 < t1
    }
}

pub(super) fn segment_hits_node(a: Point, b: Point, rect: Rect) -> bool {
    Segment { edge: 0, a, b }.intersects_node(rect)
}

pub(super) fn segments_cross(a: Point, b: Point, u: Point, v: Point) -> bool {
    Segment { edge: 0, a, b }.crosses(Segment {
        edge: 1,
        a: u,
        b: v,
    })
}

pub(super) fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5 && a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5
}

fn fixed3(value: f64) -> f64 {
    decimal_round(value, 1000)
}

pub(super) fn decimal_round(value: f64, factor: u32) -> f64 {
    // JS's toFixed(3) rounds the exact IEEE value, with halfway away
    // from zero. Avoid a second floating multiplication's rounding.
    if !value.is_finite() || value <= 0. || value >= 1e15 {
        return value;
    }
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    if exponent == 0 {
        return 0.;
    }
    let n = u128::from((bits & ((1u64 << 52) - 1)) | (1u64 << 52)) * u128::from(factor);
    let shift = 1075 - exponent;
    if shift > 127 {
        return 0.;
    }
    if shift <= 0 {
        return value;
    }
    ((n + (1u128 << (shift - 1))) >> shift) as f64 / f64::from(factor)
}

fn focus_intersection(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).min(b.x + b.w) - x,
        h: (a.y + a.h).min(b.y + b.h) - y,
    }
}

fn crossing_focus(a: Segment, b: Segment) -> Option<Point> {
    if a.h() && b.v() {
        return Some(Point { x: b.a.x, y: a.a.y });
    }
    if a.v() && b.h() {
        return Some(Point { x: a.a.x, y: b.a.y });
    }
    let (r, s) = (
        Point {
            x: a.b.x - a.a.x,
            y: a.b.y - a.a.y,
        },
        Point {
            x: b.b.x - b.a.x,
            y: b.b.y - b.a.y,
        },
    );
    let q = Point {
        x: b.a.x - a.a.x,
        y: b.a.y - a.a.y,
    };
    let cross = |u: Point, v: Point| u.x * v.y - u.y * v.x;
    let t = cross(q, s) / cross(r, s);
    let point = Point {
        x: a.a.x + t * r.x,
        y: a.a.y + t * r.y,
    };
    // Do not advertise a reason marker if an extreme projected coordinate cannot be positioned.
    (point.x.is_finite() && point.y.is_finite()).then_some(point)
}

pub fn metrics(layout: &Layout, view: Option<Size>, cheap: bool) -> Metrics {
    scan(layout, view, cheap, |_| {})
}

pub(crate) fn preview_issues(layout: &Layout, limit: usize) -> PreviewIssues<'_> {
    let limit = limit.min(MAX_PREVIEW_ISSUES);
    let mut items = Vec::with_capacity(limit);
    let all = scan(layout, None, false, |item| {
        if items.len() < limit {
            items.push(item);
        }
    });
    PreviewIssues {
        total: all.overlaps
            + all.crossings
            + all.edge_node
            + all.label_collisions
            + all.non_orthogonal,
        items,
    }
}

fn scan<'a>(
    layout: &'a Layout,
    view: Option<Size>,
    cheap: bool,
    mut found: impl FnMut(PreviewIssue<'a>),
) -> Metrics {
    let nodes = layout
        .nodes
        .iter()
        .filter(|n| n.role != Role::Join)
        .collect::<Vec<_>>();
    let segments = layout
        .edges
        .iter()
        .enumerate()
        .flat_map(|(edge, e)| {
            e.points.windows(2).map(move |w| Segment {
                edge,
                a: w[0],
                b: w[1],
            })
        })
        .collect::<Vec<_>>();
    let mut out = Metrics {
        nodes: nodes.len(),
        edges: layout.edges.len(),
        overlaps: 0,
        crossings: 0,
        edge_node: 0,
        label_collisions: 0,
        bends: layout
            .edges
            .iter()
            .map(|e| e.points.len().saturating_sub(2))
            .sum(),
        edge_length: segments
            .iter()
            .map(|s| (s.b.x - s.a.x).hypot(s.b.y - s.a.y))
            .sum::<f64>()
            .round(),
        non_orthogonal: segments.iter().filter(|s| s.diag()).count(),
        size: layout.size,
        area: layout.size.w * layout.size.h,
        aspect: fixed3(layout.size.w / layout.size.h.max(1.)),
        view: view.map(|v| {
            let (vw, vh) = ((v.w - 32.).max(1.), (v.h - 32.).max(1.));
            ViewMetrics {
                fit_zoom: fixed3(1f64.min(vw / layout.size.w).min(vh / layout.size.h)),
                scroll_axes: u8::from(layout.size.w > vw) + u8::from(layout.size.h > vh),
            }
        }),
    };
    if cheap {
        return out;
    }
    let node_grid = Grid::new(nodes.iter().map(|n| n.bounds));
    for (i, n) in nodes.iter().enumerate() {
        for j in node_grid.query(n.bounds).into_iter().filter(|&j| j > i) {
            let other = nodes[j];
            if overlaps(n.bounds, other.bounds) {
                out.overlaps += 1;
                found(PreviewIssue::NodeOverlap {
                    nodes: [n, other],
                    focus: focus_intersection(n.bounds, other.bounds),
                });
            }
        }
    }
    let edge_grid = Grid::new(segments.iter().copied().map(Segment::bounds));
    for (i, &seg) in segments.iter().enumerate() {
        let bounds = seg.bounds();
        let wire = &layout.edges[seg.edge];
        for j in edge_grid.query(bounds).into_iter().filter(|&j| j > i) {
            let other = segments[j];
            if seg.crosses(other) {
                out.crossings += 1;
                found(PreviewIssue::WireCrossing {
                    wires: [wire, &layout.edges[other.edge]],
                    focus: crossing_focus(seg, other),
                });
            }
        }
        for j in node_grid.query(bounds) {
            let n = nodes[j];
            if n.id != wire.from && n.id != wire.to && seg.intersects_node(n.bounds) {
                out.edge_node += 1;
                found(PreviewIssue::ObstructedWire { wire, obstacle: n });
            }
        }
    }
    let labels = layout
        .edges
        .iter()
        .filter_map(|e| e.label_box.map(|label| (e, label)))
        .collect::<Vec<_>>();
    let label_grid = Grid::new(labels.iter().map(|(_, r)| *r));
    for (i, &(wire, label)) in labels.iter().enumerate() {
        for j in node_grid.query(label) {
            let n = nodes[j];
            if overlaps(label, n.bounds) {
                out.label_collisions += 1;
                found(PreviewIssue::ObscuredLabel {
                    wire,
                    obstacle: n,
                    focus: focus_intersection(label, n.bounds),
                });
            }
        }
        for j in label_grid.query(label).into_iter().filter(|&j| j > i) {
            let (other, other_box) = labels[j];
            if overlaps(label, other_box) {
                out.label_collisions += 1;
                found(PreviewIssue::LabelOverlap {
                    wires: [wire, other],
                    focus: focus_intersection(label, other_box),
                });
            }
        }
    }
    for s in segments.into_iter().filter(|s| s.diag()) {
        found(PreviewIssue::NonOrthogonal {
            wire: &layout.edges[s.edge],
            segment: [s.a, s.b],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Density, Direction, Edge, PlacedNode};
    use super::*;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }
    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }
    fn seg(edge: usize, a: Point, b: Point) -> Segment {
        Segment { edge, a, b }
    }
    #[test]
    fn strict_crossings_ignore_shared_trunks_touches_and_same_edge() {
        let h = seg(0, p(0., 50.), p(100., 50.));
        assert!(h.crosses(seg(1, p(50., 0.), p(50., 100.))));
        assert!(!h.crosses(seg(1, p(50., 0.), p(50., 50.))));
        assert!(!h.crosses(seg(0, p(50., 0.), p(50., 100.))));
        assert!(!h.crosses(seg(1, p(0., 50.), p(100., 50.))));
        assert!(h.crosses(seg(1, p(25., 25.), p(75., 75.))));
        assert!(h.intersects_node(r(25., 45., 10., 10.)));
        assert!(!h.intersects_node(r(25., 49., 10., 10.))); // exact inset boundary
    }

    #[test]
    fn bounded_grid_deduplicates_and_covers_large_or_negative_ranges() {
        let cells = [
            r(-129., -129., 258., 258.),
            r(3., 3., 3., 3.),
            r(-1., -1., 1e10, 1e10),
            r(1e10, 1e10, 2., 2.),
        ];
        let grid = Grid::new(cells.into_iter());
        assert_eq!(grid.query(r(-1., -1., 3., 3.)), vec![0, 1, 2]);
        assert_eq!(grid.query(r(-1., -1., 1e10, 1e10)), vec![0, 1, 2, 3]);
        assert_eq!(fixed3(0.0625), 0.063);
        assert_eq!(fixed3(0.9994999999999999), 0.999);
    }

    #[test]
    fn full_spatial_metrics_count_real_defects_without_cheap_path_drift() {
        let node = |id: &str, bounds| PlacedNode {
            id: id.into(),
            role: Role::Action,
            kind: "action",
            label: None,
            bounds,
            depth: 0,
            block: None,
        };
        let edge = |id: &str, from: &str, points, label_box| Edge {
            id: id.into(),
            from: from.into(),
            to: "outside".into(),
            kind: "seq",
            label: None,
            points,
            label_box,
        };
        let l = Layout {
            direction: Direction::TopToBottom,
            density: Density::Normal,
            hierarchical: false,
            size: Size { w: 200., h: 100. },
            nodes: vec![
                node("origin", r(45., 45., 10., 10.)),
                node("other", r(53., 45., 10., 10.)),
            ],
            scopes: vec![],
            edges: vec![
                edge(
                    "h",
                    "origin",
                    vec![p(0., 50.), p(100., 50.)],
                    Some(r(43., 43., 10., 10.)),
                ),
                edge(
                    "v",
                    "outside",
                    vec![p(50., 0.), p(50., 100.)],
                    Some(r(40., 40., 5., 5.)),
                ),
                edge("t", "outside", vec![p(75., 0.), p(75., 50.)], None),
            ],
        };
        let measured = metrics(&l, Some(Size { w: 132., h: 132. }), false);
        assert_eq!(
            (
                measured.overlaps,
                measured.crossings,
                measured.edge_node,
                measured.label_collisions
            ),
            (1, 1, 2, 2)
        );
        assert_eq!(
            (
                measured.non_orthogonal,
                measured.bends,
                measured.edge_length
            ),
            (0, 0, 250.)
        );
        assert_eq!(
            measured.view,
            Some(ViewMetrics {
                fit_zoom: 0.5,
                scroll_axes: 1
            })
        );
        let cheap = metrics(&l, Some(Size { w: 132., h: 132. }), true);
        assert_eq!(
            cheap,
            Metrics {
                overlaps: 0,
                crossings: 0,
                edge_node: 0,
                label_collisions: 0,
                ..measured
            }
        );
    }
}
