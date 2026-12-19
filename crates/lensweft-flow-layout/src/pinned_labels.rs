//! Small deterministic branch-label correction for the pinned presentation only.
//! Never changes an edge, port, authored node, canvas extent, or clean label.
use crate::metrics::overlaps;
use crate::pinned::FixedLayout;
use crate::{Layout, Point, Rect, Role};

const GAP: f64 = 4.;
const MAX_TRAVEL: f64 = 80.;
const MAX_SEARCHED_LABELS: usize = 32;
const MAX_SEGMENTS_PER_LABEL: usize = 16;
const OFFSETS: [f64; 7] = [0., 8., -8., 20., -20., 36., -36.];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchLabelRepair {
    pub before: usize,
    pub after: usize,
    pub moved: Vec<String>,
    /// Still obscured (includes a search-budget refusal); preserve original coordinates.
    pub unresolved: Vec<String>,
}

fn count_hits(layout: &Layout, label: usize, rect: Rect) -> usize {
    layout
        .nodes
        .iter()
        .filter(|n| n.role != Role::Join && overlaps(n.bounds, rect))
        .count()
        + layout
            .edges
            .iter()
            .enumerate()
            .filter(|(i, e)| *i != label && e.label_box.is_some_and(|other| overlaps(rect, other)))
            .count()
}
fn collisions(layout: &Layout) -> usize {
    layout
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.label_box.map(|r| (i, r)))
        .map(|(i, r)| {
            layout
                .nodes
                .iter()
                .filter(|n| n.role != Role::Join && overlaps(n.bounds, r))
                .count()
                + layout
                    .edges
                    .iter()
                    .skip(i + 1)
                    .filter(|e| e.label_box.is_some_and(|other| overlaps(r, other)))
                    .count()
        })
        .sum()
}
fn center(r: Rect) -> Point {
    Point {
        x: r.x + r.w / 2.,
        y: r.y + r.h / 2.,
    }
}
fn distance_to_segment(r: Rect, a: Point, b: Point) -> f64 {
    let gap = |lo1: f64, hi1: f64, lo2: f64, hi2: f64| (lo1 - hi2).max(lo2 - hi1).max(0.);
    gap(r.x, r.x + r.w, a.x.min(b.x), a.x.max(b.x))
        + gap(r.y, r.y + r.h, a.y.min(b.y), a.y.max(b.y))
}
fn in_content(r: Rect, layout: &Layout) -> bool {
    r.x >= 0.
        && r.y >= 0.
        && r.w > 0.
        && r.h > 0.
        && r.x + r.w <= layout.size.w
        && r.y + r.h <= layout.size.h
}
fn clear_association(r: Rect, layout: &Layout, owned: usize, selected: usize) -> bool {
    layout.edges.iter().enumerate().all(|(i, edge)| {
        edge.points.windows(2).enumerate().all(|(j, p)| {
            let gap = distance_to_segment(r, p[0], p[1]);
            if i == owned && j == selected {
                gap >= GAP
            } else if i == owned {
                gap >= 1.
            }
            // same label may neighbor a bend, but cannot obscure it
            else {
                gap >= GAP + 1.
            } // a neighboring wire must be strictly farther than owning line
        })
    })
}

fn destination(layout: &Layout, owner: usize, old: Rect) -> Option<Rect> {
    let original = center(old);
    let edge = &layout.edges[owner];
    let mut best = None::<(f64, Rect)>;
    for (i, points) in edge
        .points
        .windows(2)
        .take(MAX_SEGMENTS_PER_LABEL)
        .enumerate()
    {
        let (a, b) = (points[0], points[1]);
        let horizontal = a.y == b.y && a.x != b.x;
        let vertical = a.x == b.x && a.y != b.y;
        if !horizontal && !vertical {
            continue;
        }
        let (a_long, b_long, old_long) = if horizontal {
            (a.x, b.x, original.x)
        } else {
            (a.y, b.y, original.y)
        };
        let (low, high) = (a_long.min(b_long) + GAP, a_long.max(b_long) - GAP);
        if low > high || !low.is_finite() || !high.is_finite() {
            continue;
        }
        let base = old_long.clamp(low, high);
        for step in OFFSETS {
            let along = (base + step).clamp(low, high);
            for positive in [false, true] {
                let candidate = if horizontal {
                    Rect {
                        x: along - old.w / 2.,
                        y: if positive {
                            a.y + GAP
                        } else {
                            a.y - GAP - old.h
                        },
                        ..old
                    }
                } else {
                    Rect {
                        x: if positive {
                            a.x + GAP
                        } else {
                            a.x - GAP - old.w
                        },
                        y: along - old.h / 2.,
                        ..old
                    }
                };
                let mid = center(candidate);
                let travel = (mid.x - original.x).abs() + (mid.y - original.y).abs();
                if !travel.is_finite()
                    || travel > MAX_TRAVEL
                    || best.is_some_and(|(distance, _)| travel >= distance)
                    || !in_content(candidate, layout)
                    || count_hits(layout, owner, candidate) != 0
                    || !clear_association(candidate, layout, owner, i)
                {
                    continue;
                }
                best = Some((travel, candidate));
            }
        }
    }
    best.map(|(_, r)| r)
}

pub(crate) fn resolve(fixed: &mut FixedLayout, before: usize) -> BranchLabelRepair {
    let mut out = BranchLabelRepair {
        before,
        after: before,
        ..Default::default()
    };
    if fixed.fixed.is_empty() || before == 0 {
        return out;
    }
    let l = &mut fixed.layout;
    let mut searched = 0;
    for i in 0..l.edges.len() {
        let edge = &l.edges[i];
        let Some(old) = edge
            .label_box
            .filter(|_| edge.kind == "branch" && edge.label.is_some())
        else {
            continue;
        };
        if searched >= MAX_SEARCHED_LABELS || count_hits(l, i, old) == 0 {
            continue;
        }
        searched += 1;
        if let Some(new) = destination(l, i, old) {
            l.edges[i].label_box = Some(new);
            out.moved.push(l.edges[i].id.clone());
        }
    }
    out.after = collisions(l);
    out.unresolved = l
        .edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let r = e.label_box?;
            (e.kind == "branch" && count_hits(l, i, r) > 0).then_some(e.id.clone())
        })
        .collect();
    out
}

#[cfg(test)]
mod tests {
    use super::distance_to_segment;
    use crate::metrics::metrics;
    use crate::pinned::FixedPosition;
    use crate::projection::{Projection, ProjectionMode, project};
    use crate::{Density, Direction, Kind, LayoutOpts, OracleText, Point, Step};
    use std::collections::BTreeMap;

    fn pinned_if(pin: Option<(f64, f64)>) -> Projection {
        pinned_if_direction(pin, Direction::TopToBottom)
    }

    fn pinned_if_direction(pin: Option<(f64, f64)>, direction: Direction) -> Projection {
        fn n(id: &str) -> Step {
            Step {
                id: id.into(),
                label: id.into(),
                kind: Kind::Action,
            }
        }
        let body = [
            Step {
                id: "check".into(),
                label: "Check source".into(),
                kind: Kind::If {
                    then_body: vec![n("left"), n("second")],
                    else_body: vec![n("fallback")],
                },
            },
            n("tail"),
        ];
        let moves = pin.map_or_else(BTreeMap::new, |(x, y)| {
            BTreeMap::from([(
                "left".into(),
                FixedPosition {
                    point: Point { x, y },
                    pinned: true,
                },
            )])
        });
        project(
            &body,
            &LayoutOpts {
                dir: direction,
                density: Density::Compact,
                ..LayoutOpts::default()
            },
            &OracleText,
            &moves,
            ProjectionMode::Selected { viewport: None },
        )
        .unwrap()
    }

    #[test]
    fn obstructed_else_label_moves_beside_owning_wire_without_changing_any_geometry() {
        let mut next = pinned_if(Some((343., 114.)));
        let old = next.clone();
        assert_eq!(old.final_metrics.label_collisions, 1);
        assert_eq!(old.final_metrics.edge_node, 0);
        let original = old
            .geometry
            .layout
            .edges
            .iter()
            .find(|e| e.id == "e3")
            .unwrap();
        assert_eq!(original.label.as_deref(), Some("Else"));
        let report = next.resolve_pinned_branch_labels();
        assert_eq!((report.before, report.after), (1, 0));
        assert_eq!(report.moved, ["e3"]);
        assert!(report.unresolved.is_empty());
        let after = next
            .geometry
            .layout
            .edges
            .iter()
            .find(|e| e.id == "e3")
            .unwrap();
        let moved = after.label_box.unwrap();
        assert_ne!(after.label_box, original.label_box);
        assert_eq!(moved.x + moved.w + 4., 338.);
        assert_eq!((moved.w, moved.h), (36., 14.));
        assert_eq!(
            next.final_metrics,
            metrics(&next.geometry.layout, None, false)
        );
        let second = next.resolve_pinned_branch_labels();
        assert_eq!((second.before, second.after), (0, 0));
        assert!(second.moved.is_empty() && second.unresolved.is_empty());

        // Exact untouched wire points, text, order, layout size, scopes, pins and authored bounds.
        let target = next
            .geometry
            .layout
            .edges
            .iter_mut()
            .find(|e| e.id == "e3")
            .unwrap();
        target.label_box = original.label_box;
        assert_eq!(next.geometry, old.geometry);
        assert_eq!(next.route_repair, old.route_repair);
    }

    #[test]
    fn tightly_blocked_then_keeps_original_box_and_reports_unresolved() {
        let mut view = pinned_if(Some((127., 114.)));
        let prior = view.clone();
        let report = view.resolve_pinned_branch_labels();
        assert_eq!((report.before, report.after), (1, 1));
        assert!(report.moved.is_empty());
        assert_eq!(report.unresolved, ["e1"]);
        assert_eq!(view, prior);
    }

    #[test]
    fn ordinary_unpinned_route_and_labels_remain_exact() {
        let mut view = pinned_if(None);
        let prior = view.clone();
        let report = view.resolve_pinned_branch_labels();
        assert_eq!((report.before, report.after), (0, 0));
        assert!(report.moved.is_empty() && report.unresolved.is_empty());
        assert_eq!(view, prior);
    }

    #[test]
    fn left_to_right_branch_labels_clear_single_and_double_obstructions_without_reroute() {
        let cases = [(29., 1, vec!["e1"]), (93., 3, vec!["e1", "e3"])];
        for (y, oracle_before, expected_moved) in cases {
            let mut view = pinned_if_direction(Some((332., y)), Direction::LeftToRight);
            let prior = view.clone();
            let original = &prior.geometry.layout;
            assert_eq!(original.direction, Direction::LeftToRight);
            assert!(view.geometry.pinned.contains("left"));
            assert_eq!(view.final_metrics.label_collisions, oracle_before);
            let left = original
                .nodes
                .iter()
                .find(|n| n.id == "left")
                .unwrap()
                .bounds;
            assert_eq!(
                (
                    left.x - prior.geometry.origin_shift.x,
                    left.y - prior.geometry.origin_shift.y
                ),
                (332., y),
            );
            let mut repeated = prior.clone();
            let report = view.resolve_pinned_branch_labels();
            assert_eq!(repeated.resolve_pinned_branch_labels(), report);
            assert_eq!((report.before, report.after), (oracle_before, 0));
            assert_eq!(report.moved, expected_moved);
            assert!(report.unresolved.is_empty());
            assert_eq!(repeated, view);
            let l = &view.geometry.layout;
            for (old, new) in original.edges.iter().zip(&l.edges) {
                assert_eq!(
                    (
                        &old.id,
                        &old.from,
                        &old.to,
                        old.kind,
                        &old.label,
                        &old.points
                    ),
                    (
                        &new.id,
                        &new.from,
                        &new.to,
                        new.kind,
                        &new.label,
                        &new.points
                    )
                );
                if !report.moved.contains(&new.id) {
                    assert_eq!(old.label_box, new.label_box);
                    continue;
                }
                assert_eq!(new.from, "check");
                assert_eq!(new.kind, "branch");
                let before = old.label_box.unwrap();
                let after = new.label_box.unwrap();
                assert_ne!(before, after);
                assert_eq!((after.w, after.h), (before.w, before.h));
                assert!(
                    new.points
                        .windows(2)
                        .any(|s| distance_to_segment(after, s[0], s[1]) == 4.)
                );
                assert!(
                    l.edges
                        .iter()
                        .filter(|other| other.id != new.id)
                        .all(|other| other
                            .points
                            .windows(2)
                            .all(|s| distance_to_segment(after, s[0], s[1]) >= 5.))
                );
                println!(
                    "LR pin (332, {y}): owning branch {} {}→{} label {:?}→{:?}",
                    new.id, new.from, new.to, before, after
                );
            }
            assert_eq!(view.final_metrics, metrics(l, None, false));
            for (new, old) in view.geometry.layout.edges.iter_mut().zip(&original.edges) {
                new.label_box = old.label_box;
            }
            assert_eq!(view.geometry, prior.geometry);
            assert_eq!(view.route_repair, prior.route_repair);
        }
    }
}
