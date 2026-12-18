//! Pinned presentation geometry, first preserving the r3-3 baseline as an oracle control.
//! This does not change authored nodes, Run semantics, Undo, or persistence.

use super::metrics::segment_hits_node;
use super::{Direction, Layout, Point, Rect, Role, clean};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedPosition {
    pub point: Point,
    /// Marks user pins; false preserves a supplied manual position in memory only.
    pub pinned: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct FixedLayout {
    pub layout: Layout,
    pub fixed: BTreeSet<String>,
    pub pinned: BTreeSet<String>,
    pub rerouted: BTreeSet<String>,
    pub origin_shift: Point,
}

fn overlap(a: Rect, b: Rect, gap: f64) -> bool {
    a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap
}
fn main(p: Point, tb: bool) -> f64 {
    if tb { p.y } else { p.x }
}
fn advance(p: &mut Point, tb: bool, by: f64) {
    if tb {
        p.y += by;
    } else {
        p.x += by;
    }
}
fn abstract_point(p: Point, tb: bool) -> Point {
    if tb { p } else { Point { x: p.y, y: p.x } }
}
fn abstract_rect(r: Rect, tb: bool) -> Rect {
    if tb {
        r
    } else {
        Rect {
            x: r.y,
            y: r.x,
            w: r.h,
            h: r.w,
        }
    }
}
fn start(r: Rect, tb: bool) -> f64 {
    if tb { r.y } else { r.x }
}
fn finish(r: Rect, tb: bool) -> f64 {
    if tb { r.y + r.h } else { r.x + r.w }
}
fn shift_rect(r: &mut Rect, tb: bool, delta: f64) {
    if tb {
        r.y += delta;
    } else {
        r.x += delta;
    }
}
fn length(points: &[Point]) -> f64 {
    points
        .windows(2)
        .map(|w| (w[0].x - w[1].x).abs() + (w[0].y - w[1].y).abs())
        .sum()
}
fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn normalize(out: &mut FixedLayout) {
    let l = &mut out.layout;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0f64, 0f64, 0f64, 0f64);
    for r in l
        .nodes
        .iter()
        .map(|n| n.bounds)
        .chain(l.scopes.iter().map(|s| s.bounds))
    {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x + r.w);
        max_y = max_y.max(r.y + r.h);
    }
    for p in l.edges.iter().flat_map(|e| e.points.iter()) {
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let (dx, dy) = (
        if min_x < 0. { 24. - min_x } else { 0. },
        if min_y < 0. { 24. - min_y } else { 0. },
    );
    for r in l
        .nodes
        .iter_mut()
        .map(|n| &mut n.bounds)
        .chain(l.scopes.iter_mut().map(|s| &mut s.bounds))
    {
        r.x += dx;
        r.y += dy;
    }
    for e in &mut l.edges {
        for p in &mut e.points {
            p.x += dx;
            p.y += dy;
        }
        if let Some(b) = &mut e.label_box {
            b.x += dx;
            b.y += dy;
        }
    }
    l.size.w = l.size.w.max((max_x + dx + 24.).ceil());
    l.size.h = l.size.h.max((max_y + dy + 24.).ceil());
    out.origin_shift = point(dx, dy);
}

fn reroute_incident(out: &mut FixedLayout, indices: &BTreeMap<String, usize>) {
    let l = &mut out.layout;
    let tb = l.direction == Direction::TopToBottom;
    let gap = l.density.spacing().gm / 2.;
    let solid = l
        .nodes
        .iter()
        .filter(|n| n.role != Role::Join)
        .collect::<Vec<_>>();
    for e in &mut l.edges {
        if !out.fixed.contains(&e.from) && !out.fixed.contains(&e.to) {
            continue;
        }
        let (Some(&a), Some(&b)) = (indices.get(&e.from), indices.get(&e.to)) else {
            continue;
        };
        let a = abstract_rect(l.nodes[a].bounds, tb);
        let b = abstract_rect(l.nodes[b].bounds, tb);
        let p0 = point(a.x + a.w / 2., a.y + a.h);
        let p1 = point(b.x + b.w / 2., b.y);
        let mut candidates = Vec::new();
        if p1.y >= p0.y + gap {
            for y in [(p0.y + p1.y) / 2., p0.y + gap, p1.y - gap] {
                candidates.push(vec![p0, point(p0.x, y), point(p1.x, y), p1]);
            }
        }
        let lo = p0.y.min(p1.y) - gap;
        let hi = p0.y.max(p1.y) + gap;
        let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
        for r in solid
            .iter()
            .map(|n| abstract_rect(n.bounds, tb))
            .filter(|r| r.y < hi && r.y + r.h > lo)
        {
            left = left.min(r.x);
            right = right.max(r.x + r.w);
        }
        for x in [
            right + gap,
            left - gap,
            a.x + a.w + gap,
            b.x + b.w + gap,
            a.x - gap,
            b.x - gap,
        ] {
            if !x.is_finite() {
                continue;
            }
            candidates.push(vec![
                p0,
                point(p0.x, p0.y + gap),
                point(x, p0.y + gap),
                point(x, p1.y - gap),
                point(p1.x, p1.y - gap),
                p1,
            ]);
        }
        let mut best = None;
        for candidate in candidates {
            let path = clean(candidate.into_iter());
            let hits = path
                .windows(2)
                .map(|w| {
                    solid
                        .iter()
                        .filter(|n| {
                            n.id != e.from
                                && n.id != e.to
                                && segment_hits_node(w[0], w[1], abstract_rect(n.bounds, tb))
                        })
                        .count()
                })
                .sum::<usize>();
            let score = (hits as f64) * 1e6 + ((path.len() as f64) - 2.) * 1e3 + length(&path);
            if best.as_ref().is_none_or(|(s, _)| score < *s) {
                best = Some((score, path));
            }
        }
        if let Some((_, path)) = best {
            e.points = clean(path.into_iter().map(|p| abstract_point(p, tb)));
            out.rerouted.insert(e.id.clone());
            if let Some(b) = &mut e.label_box
                && let Some(p) = e.points.get(1).or_else(|| e.points.first())
            {
                b.x = p.x + 4.;
                b.y = p.y + 2.;
            }
        }
    }
}

/// Replay the original browser pin geometry, including its known N-8 RED.
/// The improved visibility pass is separate so this baseline stays testable.
pub fn apply_fixed(layout: Layout, positions: &BTreeMap<String, FixedPosition>) -> FixedLayout {
    let mut out = FixedLayout {
        layout,
        fixed: BTreeSet::new(),
        pinned: BTreeSet::new(),
        rerouted: BTreeSet::new(),
        origin_shift: point(0., 0.),
    };
    let l = &mut out.layout;
    let tb = l.direction == Direction::TopToBottom;
    let d = l.density.spacing();
    let gap = d.gm / 2.;
    let indices = l
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect::<BTreeMap<_, _>>();
    for (id, p) in positions {
        if let Some(&i) = indices.get(id)
            && p.point.x.is_finite()
            && p.point.y.is_finite()
        {
            l.nodes[i].bounds.x = p.point.x;
            l.nodes[i].bounds.y = p.point.y;
            out.fixed.insert(id.clone());
            if p.pinned {
                out.pinned.insert(id.clone());
            }
        }
    }
    if out.fixed.is_empty() {
        return out;
    }
    for _ in 0..400 {
        let mut hit = None;
        for f in l.nodes.iter().filter(|n| out.fixed.contains(&n.id)) {
            for a in l.nodes.iter().filter(|n| !out.fixed.contains(&n.id)) {
                let threshold = start(a.bounds, tb);
                if overlap(f.bounds, a.bounds, gap) && hit.is_none_or(|(t, _)| threshold < t) {
                    hit = Some((threshold, finish(f.bounds, tb) + gap - threshold));
                }
            }
        }
        let Some((threshold, delta)) = hit else {
            break;
        };
        for n in l
            .nodes
            .iter_mut()
            .filter(|n| !out.fixed.contains(&n.id) && start(n.bounds, tb) >= threshold)
        {
            shift_rect(&mut n.bounds, tb, delta);
        }
        for e in &mut l.edges {
            for p in e.points.iter_mut().filter(|p| main(**p, tb) >= threshold) {
                advance(p, tb, delta);
            }
            if let Some(b) = &mut e.label_box
                && start(*b, tb) >= threshold
            {
                shift_rect(b, tb, delta);
            }
        }
        for s in &mut l.scopes {
            let (low, high) = (start(s.bounds, tb), finish(s.bounds, tb));
            if low >= threshold {
                shift_rect(&mut s.bounds, tb, delta);
            } else if high > threshold {
                if tb {
                    s.bounds.h += delta;
                } else {
                    s.bounds.w += delta;
                }
            }
        }
    }
    reroute_incident(&mut out, &indices);
    let l = &mut out.layout;
    for s in &mut l.scopes {
        if !s.members.iter().any(|id| out.fixed.contains(id)) {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for r in s
            .members
            .iter()
            .filter_map(|id| indices.get(id))
            .map(|&i| l.nodes[i].bounds)
        {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.x + r.w);
            y1 = y1.max(r.y + r.h);
        }
        if x0.is_finite() {
            let (x, y) = (x0 - d.pad, y0 - d.pad - d.lbl - 6.);
            s.bounds = Rect {
                x,
                y,
                w: x1 + d.pad - x,
                h: y1 + d.pad - y,
            };
        }
    }
    normalize(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, LayoutOpts, OracleText, Step, layout};

    #[test]
    fn missing_and_non_finite_pins_are_exactly_noop() {
        let body = [Step {
            id: "action".into(),
            label: "Test".into(),
            kind: Kind::Action,
        }];
        let original = layout(&body, &LayoutOpts::default(), &OracleText);
        let moves = BTreeMap::from([
            (
                "action".into(),
                FixedPosition {
                    point: point(f64::NAN, 70.),
                    pinned: true,
                },
            ),
            (
                "not-a-member".into(),
                FixedPosition {
                    point: point(900., 500.),
                    pinned: true,
                },
            ),
        ]);
        let result = apply_fixed(original.clone(), &moves);
        assert_eq!(result.layout, original);
        assert!(result.fixed.is_empty());
        assert!(result.pinned.is_empty());
        assert!(result.rerouted.is_empty());
    }

    #[test]
    fn manual_pin_stays_fixed_and_orthogonal_after_current_origin_offset() {
        let body = [Step {
            id: "action".into(),
            label: "Test".into(),
            kind: Kind::Action,
        }];
        for dir in [Direction::TopToBottom, Direction::LeftToRight] {
            let original = layout(
                &body,
                &LayoutOpts {
                    dir,
                    ..LayoutOpts::default()
                },
                &OracleText,
            );
            let wanted = point(-96., -80.);
            let moves = BTreeMap::from([(
                "action".into(),
                FixedPosition {
                    point: wanted,
                    pinned: true,
                },
            )]);
            let result = apply_fixed(original, &moves);
            let bounds = result
                .layout
                .nodes
                .iter()
                .find(|node| node.id == "action")
                .unwrap()
                .bounds;
            assert_eq!(
                point(
                    bounds.x - result.origin_shift.x,
                    bounds.y - result.origin_shift.y
                ),
                wanted
            );
            assert_eq!(result.pinned, BTreeSet::from(["action".into()]));
            assert_eq!(result.rerouted.len(), 2);
            assert!(result.layout.edges.iter().all(|e| {
                e.points
                    .windows(2)
                    .all(|p| p[0].x == p[1].x || p[0].y == p[1].y)
            }));
        }
    }
}
