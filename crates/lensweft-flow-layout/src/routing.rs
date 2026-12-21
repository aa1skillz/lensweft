//! Bounded orthogonal visibility repair for the read-only pinned projection.
//! A candidate can only replace a route if it reduces node intersections and
//! does not regress the exact global defects. Never modifies workflow state.
use super::metrics::{Metrics, metrics, segment_hits_node, segments_cross};
use super::pinned::FixedLayout;
use super::{Layout, Point, Rect, Role};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const MAX_GRID_POINTS: usize = 16_384;
const MAX_SEARCHES: usize = 96;
const PADDINGS: [f64; 4] = [24., 72., 200., 480.];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteRepair {
    pub repaired: Vec<String>,
    /// Current routes still touching unrelated solid nodes, including escape paths refused by limits.
    pub unresolved: Vec<String>,
    pub reached_search_limit: bool,
}

#[derive(Clone, Copy, Debug)]
struct Cost {
    crossings: usize,
    bends: usize,
    distance: f64,
}
impl Cost {
    const ZERO: Self = Self {
        crossings: 0,
        bends: 0,
        distance: 0.,
    };
    fn compare(self, other: Self) -> Ordering {
        self.crossings
            .cmp(&other.crossings)
            .then_with(|| self.bends.cmp(&other.bends))
            .then_with(|| self.distance.total_cmp(&other.distance))
    }
}

#[derive(Clone, Copy, Debug)]
struct QueueItem {
    cost: Cost,
    state: usize,
}
impl Ord for QueueItem {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cost
            .compare(other.cost)
            .then_with(|| self.state.cmp(&other.state))
            .reverse()
    }
}
impl PartialOrd for QueueItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for QueueItem {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for QueueItem {}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite()
}
fn inside(p: Point, r: Rect) -> bool {
    p.x > r.x + 1. && p.x < r.x + r.w - 1. && p.y > r.y + 1. && p.y < r.y + r.h - 1.
}
fn bounds_hit(a: Rect, b: Rect) -> bool {
    a.x <= b.x + b.w && a.y <= b.y + b.h && a.x + a.w >= b.x && a.y + a.h >= b.y
}
fn segment_bounds(a: Point, b: Point) -> Rect {
    Rect {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        w: (a.x - b.x).abs(),
        h: (a.y - b.y).abs(),
    }
}
fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).abs() + (a.y - b.y).abs()
}

fn grid_axis(mut positions: Vec<f64>, low: f64, high: f64) -> Vec<f64> {
    positions.retain(|x| x.is_finite() && *x >= low && *x <= high);
    positions.sort_by(f64::total_cmp);
    positions.dedup_by(|x, y| *x == *y);
    positions
}
fn locate(values: &[f64], value: f64) -> Option<usize> {
    values.binary_search_by(|v| v.total_cmp(&value)).ok()
}

fn visibility_path(
    begin: Point,
    end: Point,
    obstacles: &[Rect],
    other_segments: &[(Point, Point)],
    padding: f64,
) -> Option<Vec<Point>> {
    // Do not move original wire ports or permit unbounded search / negative canvas coordinates.
    let bounds = segment_bounds(begin, end);
    let (left, top) = ((bounds.x - padding).max(0.), (bounds.y - padding).max(0.));
    let (right, bottom) = (bounds.x + bounds.w + padding, bounds.y + bounds.h + padding);
    let area = Rect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    };
    let obstacles = obstacles
        .iter()
        .copied()
        .filter(|r| bounds_hit(*r, area))
        .collect::<Vec<_>>();
    let relevant = other_segments
        .iter()
        .copied()
        .filter(|&(a, b)| bounds_hit(segment_bounds(a, b), area))
        .collect::<Vec<_>>();
    let mut x = vec![begin.x, end.x];
    let mut y = vec![begin.y, end.y];
    for r in &obstacles {
        x.extend([
            ((r.x - 2.) * 2.).floor() / 2.,
            ((r.x + r.w + 2.) * 2.).ceil() / 2.,
        ]);
        y.extend([
            ((r.y - 2.) * 2.).floor() / 2.,
            ((r.y + r.h + 2.) * 2.).ceil() / 2.,
        ]);
    }
    let x = grid_axis(x, left, right);
    let y = grid_axis(y, top, bottom);
    let nx = x.len();
    let count = nx.checked_mul(y.len())?;
    if count == 0 || count > MAX_GRID_POINTS {
        return None;
    }
    let index = |p: Point| Some(locate(&y, p.y)? * nx + locate(&x, p.x)?);
    let at = |v: usize| point(x[v % nx], y[v / nx]);
    let start = index(begin)?;
    let target = index(end)?;
    let valid = (0..count)
        .map(|v| !obstacles.iter().any(|r| inside(at(v), *r)))
        .collect::<Vec<_>>();
    if !valid[start] || !valid[target] {
        return None;
    }

    // State 0: initial direction unknown, 1: previous segment horizontal, 2: vertical.
    let mut distance_to = vec![None::<Cost>; count * 3];
    let mut predecessors = vec![None; count * 3];
    let mut queue = BinaryHeap::new();
    distance_to[start * 3] = Some(Cost::ZERO);
    queue.push(QueueItem {
        cost: Cost::ZERO,
        state: start * 3,
    });
    while let Some(QueueItem { state, cost }) = queue.pop() {
        if distance_to[state].is_some_and(|best| cost.compare(best).is_gt()) {
            continue;
        }
        let (v, previous_axis) = (state / 3, state % 3);
        if v == target {
            let mut path = vec![at(v)];
            let mut now = state;
            while let Some(parent) = predecessors[now] {
                now = parent;
                path.push(at(parent / 3));
            }
            path.reverse();
            return Some(path);
        }
        let (column, row) = (v % nx, v / nx);
        for (candidate, axis) in [
            (if column > 0 { Some(v - 1) } else { None }, 1),
            ((column + 1 < nx).then_some(v + 1), 1),
            (if row > 0 { Some(v - nx) } else { None }, 2),
            ((row + 1 < y.len()).then_some(v + nx), 2),
        ] {
            let Some(next) = candidate else {
                continue;
            };
            if !valid[next] {
                continue;
            }
            let (a, b) = (at(v), at(next));
            if obstacles.iter().any(|r| segment_hits_node(a, b, *r)) {
                continue;
            }
            let crossings = relevant
                .iter()
                .filter(|&&(u, v)| segments_cross(a, b, u, v))
                .count();
            let total = Cost {
                crossings: cost.crossings + crossings,
                bends: cost.bends + usize::from(previous_axis != 0 && previous_axis != axis),
                distance: cost.distance + distance(a, b),
            };
            let key = next * 3 + axis;
            if distance_to[key].is_none_or(|best| total.compare(best).is_lt()) {
                predecessors[key] = Some(state);
                distance_to[key] = Some(total);
                queue.push(QueueItem {
                    cost: total,
                    state: key,
                });
            }
        }
    }
    None
}

fn between(a: f64, b: f64, c: f64) -> bool {
    b >= a.min(c) && b <= a.max(c)
}
fn compact_route(points: impl IntoIterator<Item = Point>) -> Vec<Point> {
    let mut out = Vec::<Point>::new();
    for p in points {
        if out.last() == Some(&p) {
            continue;
        }
        if let [.., a, b] = out.as_slice()
            && ((a.x == b.x && b.x == p.x && between(a.y, b.y, p.y))
                || (a.y == b.y && b.y == p.y && between(a.x, b.x, p.x)))
        {
            out.pop();
        }
        out.push(p);
    }
    out
}
fn direction(a: Point, b: Point) -> (i8, i8) {
    let delta = |a: f64, b: f64| {
        if a < b {
            1
        } else if a > b {
            -1
        } else {
            0
        }
    };
    (delta(a.x, b.x), delta(a.y, b.y))
}
fn has_same_approach(candidate: &[Point], old: &[Point]) -> bool {
    candidate.len() >= 2
        && candidate.first() == old.first()
        && candidate.last() == old.last()
        && direction(candidate[0], candidate[1]) == direction(old[0], old[1])
        && direction(
            candidate[candidate.len() - 1],
            candidate[candidate.len() - 2],
        ) == direction(old[old.len() - 1], old[old.len() - 2])
}
fn stub(a: Point, b: Point, solid: &[Rect]) -> Point {
    let (x, y) = direction(a, b);
    let endpoint = |reach: f64| {
        point(
            a.x + f64::from(x) * reach.min((b.x - a.x).abs() / 2.),
            a.y + f64::from(y) * reach.min((b.y - a.y).abs() / 2.),
        )
    };
    let preferred = endpoint(8.);
    if solid.iter().any(|r| segment_hits_node(a, preferred, *r)) {
        // Preserve the port and direction but allow an earlier bend when
        // a pin obstructs the preferred approach. This does not waive the
        // later exact obstacle and defect checks.
        endpoint(2.)
    } else {
        preferred
    }
}
fn hits_at(points: &[Point], obstacles: &[Rect]) -> Vec<usize> {
    points
        .windows(2)
        .enumerate()
        .filter_map(|(i, p)| {
            obstacles
                .iter()
                .any(|r| segment_hits_node(p[0], p[1], *r))
                .then_some(i + 1)
        })
        .collect()
}
fn safe_repair(after: &Metrics, before: &Metrics) -> bool {
    after.edge_node < before.edge_node
        && after.crossings <= before.crossings
        && after.overlaps <= before.overlaps
        && after.label_collisions <= before.label_collisions
        && after.non_orthogonal <= before.non_orthogonal
}
fn frame_routes(l: &mut Layout) {
    for p in l.edges.iter().flat_map(|e| e.points.iter()) {
        l.size.w = l.size.w.max((p.x + 24.).ceil());
        l.size.h = l.size.h.max((p.y + 24.).ceil());
    }
}

/// Repair post-displacement wire/node intersections in the pinned view only.
/// Unaffected wire identity, labels, port positions/directions, scopes, and pinned nodes are unchanged.
pub fn repair_obstructed_wires(fixed: &mut FixedLayout) -> RouteRepair {
    let mut report = RouteRepair::default();
    if fixed.fixed.is_empty() {
        return report;
    }
    let l = &mut fixed.layout;
    let mut baseline = metrics(l, None, false);
    if baseline.edge_node == 0 {
        return report;
    }
    let mut remaining = MAX_SEARCHES;
    for i in 0..l.edges.len() {
        let e = &l.edges[i];
        let solid = l
            .nodes
            .iter()
            .filter(|n| n.role != Role::Join && n.id != e.from && n.id != e.to)
            .map(|n| n.bounds)
            .collect::<Vec<_>>();
        if hits_at(&e.points, &solid).is_empty() {
            continue;
        }
        let id = e.id.clone();
        if remaining == 0 {
            report.reached_search_limit = true;
            report.unresolved.push(id);
            continue;
        }
        let original = e.points.clone();
        if original.len() < 2 || original.iter().any(|p| !finite(*p)) {
            report.unresolved.push(id);
            continue;
        }
        let obstacles = l
            .nodes
            .iter()
            .filter(|n| n.role != Role::Join || n.id == e.from || n.id == e.to)
            .map(|n| n.bounds)
            .collect::<Vec<_>>();
        let original_other = l
            .edges
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, e)| e.points.windows(2).map(|p| (p[0], p[1])))
            .collect::<Vec<_>>();
        let mut expanded = vec![original[0], stub(original[0], original[1], &solid)];
        expanded.extend_from_slice(&original[1..original.len() - 1]);
        expanded.push(stub(
            original[original.len() - 1],
            original[original.len() - 2],
            &solid,
        ));
        expanded.push(original[original.len() - 1]);
        let hits = hits_at(&expanded, &solid);
        let (first, last) = (1, expanded.len() - 2);
        let (Some(&start_hit), Some(&end_hit)) = (hits.first(), hits.last()) else {
            report.unresolved.push(id);
            continue;
        };
        if start_hit <= first || end_hit > last {
            report.unresolved.push(id); // A port approach would have to change.
            continue;
        }
        let (mut low, mut high) = (start_hit - 1, end_hit);
        while low > first && obstacles.iter().any(|r| inside(expanded[low], *r)) {
            low -= 1;
        }
        while high < last && obstacles.iter().any(|r| inside(expanded[high], *r)) {
            high += 1;
        }
        let windows = [
            (low, high),
            ((low - 1).max(first), high),
            (low, (high + 1).min(last)),
            (first, last),
        ];
        let mut tried = Vec::new();
        let mut accepted = false;
        'windows: for (from, to) in windows {
            if tried.contains(&(from, to)) {
                continue;
            }
            tried.push((from, to));
            for padding in PADDINGS {
                if remaining == 0 {
                    report.reached_search_limit = true;
                    break 'windows;
                }
                remaining -= 1;
                let Some(path) = visibility_path(
                    expanded[from],
                    expanded[to],
                    &obstacles,
                    &original_other,
                    padding,
                ) else {
                    continue;
                };
                let candidate = compact_route(
                    expanded[..from]
                        .iter()
                        .copied()
                        .chain(path)
                        .chain(expanded[to + 1..].iter().copied()),
                );
                if !has_same_approach(&candidate, &original)
                    || !hits_at(&candidate, &solid).is_empty()
                {
                    continue;
                }
                l.edges[i].points = candidate;
                let next = metrics(l, None, false);
                if safe_repair(&next, &baseline) {
                    baseline = next;
                    accepted = true;
                    break 'windows;
                }
                l.edges[i].points.clone_from(&original);
            }
        }
        if accepted {
            report.repaired.push(id);
        } else {
            report.unresolved.push(id);
        }
    }
    if !report.repaired.is_empty() {
        frame_routes(l);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_avoids_body_interiors_and_keeps_exact_ports() {
        let begin = point(20.25, 10.5);
        let end = point(20.25, 110.5);
        let body = Rect {
            x: 10.,
            y: 48.,
            w: 30.,
            h: 20.,
        };
        let path = visibility_path(begin, end, &[body], &[], 24.).unwrap();
        assert_eq!(path.first(), Some(&begin));
        assert_eq!(path.last(), Some(&end));
        assert!(
            path.windows(2)
                .all(|p| direction(p[0], p[1]).0 == 0 || direction(p[0], p[1]).1 == 0)
        );
        assert!(hits_at(&path, &[body]).is_empty());
        assert_eq!(visibility_path(begin, end, &[body], &[], 24.), Some(path));
    }

    #[test]
    fn visibility_refuses_origin_inside_solid_obstacle() {
        let body = Rect {
            x: 10.,
            y: 48.,
            w: 30.,
            h: 20.,
        };
        assert!(visibility_path(point(20., 55.), point(20., 110.), &[body], &[], 24.).is_none());
    }

    #[test]
    fn nested_pinned_wire_uses_clearance_shorter_than_preferred_port_stub() {
        use crate::pinned::{FixedPosition, apply_fixed};
        use crate::{Kind, LayoutOpts, OracleText, Step, layout};
        use std::collections::BTreeMap;

        let action = |id: &str| Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        };
        let body = [
            action("a"),
            Step {
                id: "if".into(),
                label: "If".into(),
                kind: Kind::If {
                    then_body: vec![action("b"), action("c")],
                    else_body: vec![action("d"), action("e")],
                },
            },
            action("f"),
        ];
        let mut geometry = apply_fixed(
            layout(&body, &LayoutOpts::default(), &OracleText),
            &BTreeMap::from([
                (
                    "a".into(),
                    FixedPosition {
                        point: point(70., 380.),
                        pinned: true,
                    },
                ),
                (
                    "c".into(),
                    FixedPosition {
                        point: point(24., 325.),
                        pinned: true,
                    },
                ),
            ]),
        );
        let original = geometry.clone();
        let before = metrics(&original.layout, None, false);
        assert_eq!(before.overlaps, 0);
        assert!(
            before.edge_node > 0,
            "the fixed geometry must obstruct wires"
        );
        let report = repair_obstructed_wires(&mut geometry);
        assert_eq!(report.repaired, ["e0", "e3"]);
        assert!(report.unresolved.is_empty() && !report.reached_search_limit);
        let after = metrics(&geometry.layout, None, false);
        assert_eq!(after.edge_node, 0);
        assert!(after.crossings <= before.crossings);
        assert!(after.label_collisions <= before.label_collisions);
        assert_eq!(after.non_orthogonal, 0);
        assert_eq!(geometry.pinned, original.pinned);
        assert_eq!(geometry.layout.nodes, original.layout.nodes);
        assert_eq!(geometry.layout.scopes, original.layout.scopes);
        for (new, old) in geometry.layout.edges.iter().zip(&original.layout.edges) {
            assert_eq!(
                (&new.id, &new.from, &new.to, new.kind),
                (&old.id, &old.from, &old.to, old.kind)
            );
            assert_eq!((&new.label, new.label_box), (&old.label, old.label_box));
            assert!(has_same_approach(&new.points, &old.points));
            if !report.repaired.contains(&old.id) {
                assert_eq!(new, old);
            }
        }
        let mut replay = original;
        assert_eq!(repair_obstructed_wires(&mut replay), report);
        assert_eq!(replay, geometry);
        assert_eq!(repair_obstructed_wires(&mut replay), RouteRepair::default());
    }

    #[test]
    fn compaction_does_not_reverse_port_approach() {
        let old = [point(0., 0.), point(0., 20.), point(20., 20.)];
        let candidate = compact_route([
            point(0., 0.),
            point(0., 8.),
            point(0., -3.),
            point(20., -3.),
            point(20., 20.),
        ]);
        assert_eq!(candidate[1], point(0., 8.));
        assert!(!has_same_approach(&candidate, &old));
    }
}
