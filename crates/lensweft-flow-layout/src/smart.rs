//! Pure r3-3 Smart layout ranking. Viewport history stays caller-owned.

use super::metrics::{Metrics, decimal_round, metrics};
use super::{Density, Direction, FlowView, Kind, Layout, LayoutOpts, Size, TextMeasure, layout};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrangement {
    pub direction: Direction,
    pub density: Density,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Lock {
    pub direction: Option<Direction>,
    pub density: Option<Density>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    pub scroll_travel: f64,
    pub two_axis_scroll: f64,
    pub fit_loss: f64,
    pub aspect: f64,
    pub length: f64,
    pub bends: f64,
    pub density: f64,
    pub direction: f64,
    pub defects: f64,
}
impl Score {
    pub fn total(self) -> f64 {
        decimal_round(
            self.scroll_travel
                + self.two_axis_scroll
                + self.fit_loss
                + self.aspect
                + self.length
                + self.bends
                + self.density
                + self.direction
                + self.defects,
            10_000,
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub arrangement: Arrangement,
    pub metrics: Metrics,
    pub score: Score,
    pub verified: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub selected: Arrangement,
    pub kept: bool,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, Copy)]
pub struct PreviousView<'a> {
    /// Opaque caller-owned structural identity. No persistence or AST edits.
    pub signature: &'a str,
    pub size: Size,
}

pub fn needs_reevaluation(previous: Option<PreviousView<'_>>, signature: &str, size: Size) -> bool {
    let Some(previous) = previous else {
        return true;
    };
    previous.signature != signature
        || (size.w - previous.size.w).abs() / previous.size.w.max(1.) > 0.2
        || (size.h - previous.size.h).abs() / previous.size.h.max(1.) > 0.2
}

fn directions() -> [Direction; 2] {
    [Direction::TopToBottom, Direction::LeftToRight]
}

fn allowed(lock: Lock) -> Vec<Arrangement> {
    let mut out = Vec::new();
    let densities: &[Density] = match lock.density {
        Some(Density::Compact) => &[Density::Compact],
        Some(Density::Normal) => &[Density::Normal],
        Some(Density::Spacious) => &[Density::Spacious],
        None => &[Density::Normal, Density::Compact],
    };
    for &density in densities {
        for direction in directions() {
            if lock.direction.is_none_or(|required| required == direction) {
                out.push(Arrangement { direction, density });
            }
        }
    }
    out
}

fn defects(m: Metrics) -> usize {
    m.overlaps + m.crossings + m.edge_node + m.label_collisions
}

fn score(m: Metrics, candidate: Arrangement, view: Size) -> Score {
    let v = m.view.expect("Smart metrics own the current viewport");
    let (vw, vh) = ((view.w - 32.).max(1.), (view.h - 32.).max(1.));
    let (width, height) = (m.size.w, m.size.h);
    let travel = (width - vw).max(0.) / vw + (height - vh).max(0.) / vh;
    let aspect = (m.aspect.max(0.001) / (vw / vh).max(0.001)).ln().abs();
    let nodes = (m.nodes as f64).max(1.);
    Score {
        scroll_travel: 1.5 * (1. + travel).log2(),
        two_axis_scroll: if v.scroll_axes == 2 { 0.6 } else { 0. },
        fit_loss: 1. - v.fit_zoom,
        aspect: 0.35 * aspect.min(4.),
        length: 0.15 * m.edge_length / (nodes * 120.),
        bends: 0.1 * (m.bends as f64) / nodes,
        density: if candidate.density == Density::Compact {
            0.2
        } else {
            0.
        },
        direction: if candidate.direction == Direction::LeftToRight {
            0.12
        } else {
            0.
        },
        defects: 5. * (defects(m) as f64),
    }
}

/// Compare an unpinned Smart preview with stacked If arms at the same
/// direction and density. Fixed projections never enter this path.
pub fn preview_if_arms(
    body: &FlowView,
    options: &LayoutOpts,
    view: Size,
    text: &dyn TextMeasure,
    original: Layout,
) -> Layout {
    let arrangement = Arrangement {
        direction: original.direction,
        density: original.density,
    };
    let hidden = |size: Size| match arrangement.direction {
        Direction::TopToBottom => size.w > view.w,
        Direction::LeftToRight => size.h > view.h,
    };
    if options.hierarchical
        || !hidden(original.size)
        || !body.iter().any(|step| matches!(step.kind, Kind::If { .. }))
    {
        return original;
    }
    let opts = LayoutOpts {
        dir: arrangement.direction,
        density: arrangement.density,
        ..options.clone()
    };
    let stacked = super::routed_layout(&super::measure_variant(body, &opts, text, true), text);
    let cost =
        |m: Metrics| score(m, arrangement, view).total() + if hidden(m.size) { 0.6 } else { 0. };
    let candidate = metrics(&stacked, Some(view), false);
    if defects(candidate) == 0
        && candidate.non_orthogonal == 0
        && cost(candidate) < cost(metrics(&original, Some(view), false))
    {
        stacked
    } else {
        original
    }
}

fn count(body: &FlowView) -> usize {
    body.iter()
        .map(|node| {
            1 + match &node.kind {
                Kind::If {
                    then_body,
                    else_body,
                } => count(then_body) + count(else_body),
                Kind::Switch {
                    cases,
                    default_body,
                } => cases.iter().map(|c| count(&c.body)).sum::<usize>() + count(default_body),
                Kind::ForEach(body) | Kind::While(body) => count(body),
                Kind::Try {
                    body,
                    catch,
                    finally,
                } => count(body) + count(catch) + count(finally),
                _ => 0,
            }
        })
        .sum()
}

fn rank(rows: &mut [Candidate]) {
    // The oracle uses lexical direction as the score tie break. Stable sort
    // keeps insertion order for equal score and the same direction.
    let direction_rank = |d| u8::from(d == Direction::TopToBottom);
    rows.sort_by(|a, b| {
        a.score.total().total_cmp(&b.score.total()).then_with(|| {
            direction_rank(a.arrangement.direction).cmp(&direction_rank(b.arrangement.direction))
        })
    });
}
fn pick(rows: &[Candidate], previous: Option<Arrangement>) -> usize {
    previous
        .and_then(|p| rows.iter().position(|row| row.arrangement == p))
        .filter(|&index| rows[index].score.total() <= rows[0].score.total() * 1.15 + 0.02)
        .unwrap_or(0)
}

/// Compare the two directions and Normal/Compact defaults, or the explicit
/// allowed lock. For larger flows rank cheaply before measuring candidates
/// that could actually be presented. Any measured defect triggers full ranking.
pub fn choose(
    body: &FlowView,
    view: Size,
    options: &LayoutOpts,
    lock: Lock,
    previous: Option<Arrangement>,
    text: &dyn TextMeasure,
) -> Choice {
    choose_with_geometry(body, view, options, lock, previous, text).0
}

/// Keep one measured geometry per eligible arrangement for this call only.
/// Recheck full metrics on exactly those same coordinates. Return the selected
/// geometry to the presentation pipeline without a second text measurement.
pub(super) fn choose_with_geometry(
    body: &FlowView,
    view: Size,
    options: &LayoutOpts,
    lock: Lock,
    previous: Option<Arrangement>,
    text: &dyn TextMeasure,
) -> (Choice, Layout) {
    let geometries: Vec<_> = allowed(lock)
        .into_iter()
        .map(|arrangement| {
            let opts = LayoutOpts {
                dir: arrangement.direction,
                density: arrangement.density,
                ..options.clone()
            };
            (arrangement, layout(body, &opts, text))
        })
        .collect();
    let estimate = |(arrangement, geometry): &(Arrangement, Layout), verified: bool| {
        let m = metrics(geometry, Some(view), !verified);
        Candidate {
            arrangement: *arrangement,
            metrics: m,
            score: score(m, *arrangement, view),
            verified,
        }
    };
    let evaluate = |full| {
        let mut rows: Vec<_> = geometries
            .iter()
            .map(|candidate| estimate(candidate, full))
            .collect();
        rank(&mut rows);
        rows
    };
    let verified = |arrangement| {
        let source = geometries
            .iter()
            .find(|(option, _)| *option == arrangement)
            .expect("ranked arrangement comes from the current allowed set");
        estimate(source, true)
    };
    let big = count(body) > 150;
    let mut rows = evaluate(!big);
    if big {
        let full = verified(rows[0].arrangement);
        if defects(full.metrics) > 0 {
            rows = evaluate(true);
        } else {
            rows[0] = full;
        }
    }
    let mut i = pick(&rows, previous);
    if !rows[i].verified {
        // The previous arrangement may win hysteresis after the quick
        // winner was verified. Never present an unmeasured candidate.
        let full = verified(rows[i].arrangement);
        if defects(full.metrics) > 0 {
            rows = evaluate(true);
            i = pick(&rows, previous);
        } else {
            rows[i] = full;
        }
    }
    let selected = rows[i].arrangement;
    let geometry = geometries
        .into_iter()
        .find(|(arrangement, _)| *arrangement == selected)
        .expect("selected arrangement was measured")
        .1;
    (
        Choice {
            selected,
            kept: i != 0,
            candidates: rows,
        },
        geometry,
    )
}

#[cfg(test)]
mod tests {
    use super::super::{OracleText, Step};
    use super::*;

    #[test]
    fn strict_twenty_percent_or_real_structure_change() {
        let size = Size { w: 100., h: 200. };
        let old = PreviousView {
            signature: "proof",
            size,
        };
        assert!(!needs_reevaluation(
            Some(old),
            "proof",
            Size { w: 120., h: 160. }
        ));
        assert!(needs_reevaluation(
            Some(old),
            "proof",
            Size { w: 120.01, h: 160. }
        ));
        assert!(needs_reevaluation(
            Some(old),
            "proof",
            Size { w: 120., h: 159.99 }
        ));
        assert!(needs_reevaluation(Some(old), "new", size));
        assert!(needs_reevaluation(None, "proof", size));
    }

    #[test]
    fn locked_spacious_and_large_hysteretic_result_stays_verified() {
        let steps = (0..180)
            .map(|i| Step {
                id: format!("s{i}"),
                label: "Synthetic".into(),
                kind: Kind::Action,
            })
            .collect::<Vec<_>>();
        let view = Size { w: 802., h: 585. };
        let opts = LayoutOpts::default();
        let winner = choose(&steps, view, &opts, Lock::default(), None, &OracleText);
        assert_eq!(winner.candidates.len(), 4);
        assert_eq!(
            winner.selected,
            Arrangement {
                direction: Direction::TopToBottom,
                density: Density::Compact
            }
        );
        assert_eq!(winner.candidates[0].score.total(), 9.1704);
        let old = Arrangement {
            direction: Direction::TopToBottom,
            density: Density::Normal,
        };
        let original = winner
            .candidates
            .iter()
            .find(|c| c.arrangement == old)
            .unwrap();
        assert!(!original.verified);
        assert_eq!(original.score.total(), 9.5267);
        let next = choose(&steps, view, &opts, Lock::default(), Some(old), &OracleText);
        assert!(next.kept);
        assert_eq!(next.selected, old);
        assert!(
            next.candidates
                .iter()
                .any(|c| c.arrangement == next.selected && c.verified)
        );
        let lock = Lock {
            direction: Some(Direction::LeftToRight),
            density: Some(Density::Spacious),
        };
        let locked = choose(
            &steps,
            view,
            &opts,
            lock,
            Some(winner.selected),
            &OracleText,
        );
        assert_eq!(locked.candidates.len(), 1);
        assert_eq!(
            locked.selected,
            Arrangement {
                direction: Direction::LeftToRight,
                density: Density::Spacious
            }
        );
        assert!(locked.candidates[0].verified);
        assert!(!locked.kept);
    }
}
