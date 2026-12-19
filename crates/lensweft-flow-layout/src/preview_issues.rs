//! Read-only diagnostic markers on the actual current Flowchart projection.
//! These are geometry references, not Editor commands, persisted state or Runtime results.
use crate::{Edge, PlacedNode, Point, Rect};

/// Bound the number of witness references a preview can retain, without limiting counts.
pub const MAX_PREVIEW_ISSUES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PreviewIssue<'a> {
    NodeOverlap {
        nodes: [&'a PlacedNode; 2],
        focus: Rect,
    },
    WireCrossing {
        wires: [&'a Edge; 2],
        focus: Option<Point>,
    },
    ObstructedWire {
        wire: &'a Edge,
        obstacle: &'a PlacedNode,
    },
    ObscuredLabel {
        wire: &'a Edge,
        obstacle: &'a PlacedNode,
        focus: Rect,
    },
    LabelOverlap {
        wires: [&'a Edge; 2],
        focus: Rect,
    },
    NonOrthogonal {
        wire: &'a Edge,
        segment: [Point; 2],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewIssues<'a> {
    /// Exact occurrence count, including unnamed or overlapping-screen witnesses.
    pub total: usize,
    /// Stable order on the input projection; not a severity ranking.
    pub items: Vec<PreviewIssue<'a>>,
}
impl PreviewIssues<'_> {
    pub fn omitted(&self) -> usize {
        self.total - self.items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::metrics;
    use crate::pinned::FixedPosition;
    use crate::projection::{ProjectionMode, project};
    use crate::{Density, Direction, Kind, LayoutOpts, OracleText, Point, Step};
    use std::collections::BTreeMap;

    fn action(id: &str) -> Step {
        Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        }
    }

    #[test]
    fn preview_names_actual_obstruction_and_focuses_only_the_label_intersection() {
        let ast = [
            Step {
                id: "check".into(),
                label: "Check source".into(),
                kind: Kind::If {
                    then_body: vec![action("left"), action("second")],
                    else_body: vec![action("fallback")],
                },
            },
            action("tail"),
        ];
        let moves = BTreeMap::from([(
            "left".into(),
            FixedPosition {
                point: Point { x: 343., y: 114. },
                pinned: true,
            },
        )]);
        let mut projection = project(
            &ast,
            &LayoutOpts {
                density: Density::Compact,
                ..LayoutOpts::default()
            },
            &OracleText,
            &moves,
            ProjectionMode::Selected { viewport: None },
        )
        .unwrap();
        let before = projection.clone();
        let budget_zero = projection.preview_issues(0);
        assert_eq!(budget_zero.total, 1);
        assert_eq!(budget_zero.omitted(), 1);
        assert!(budget_zero.items.is_empty());
        let detailed = projection.preview_issues(4);
        let [
            PreviewIssue::ObscuredLabel {
                wire,
                obstacle,
                focus,
            },
        ] = detailed.items.as_slice()
        else {
            panic!("expected one actual pinned obstruction: {detailed:?}");
        };
        assert_eq!(
            (&wire.id[..], &wire.from[..], &wire.to[..]),
            ("e3", "check", "fallback")
        );
        assert_eq!(wire.label.as_deref(), Some("Else"));
        assert_eq!(obstacle.id, "left");
        assert_eq!(
            *focus,
            Rect {
                x: 343.,
                y: 114.,
                w: 36.,
                h: 14.
            }
        );
        assert_eq!(detailed.total, 1);
        assert_eq!(detailed.omitted(), 0);
        assert_eq!(projection, before);
        assert_eq!(projection.resolve_pinned_branch_labels().after, 0);
        assert_eq!(
            projection.preview_issues(4),
            PreviewIssues {
                total: 0,
                items: vec![]
            }
        );
    }

    #[test]
    fn preview_caps_actual_crossings_and_reports_exact_focus_without_moving_wires() {
        use crate::{Edge, Layout, Size};
        let line = |id: String, first: Point, last: Point| Edge {
            id,
            from: "source".into(),
            to: "target".into(),
            kind: "seq",
            label: None,
            points: vec![first, last],
            label_box: None,
        };
        let mut edges = vec![line(
            "crossbar".into(),
            Point { x: 10., y: 40. },
            Point { x: 200., y: 40. },
        )];
        for i in 0..40 {
            let x = 14. + 4. * f64::from(i);
            edges.push(line(
                format!("lane{i}"),
                Point { x, y: 10. },
                Point { x, y: 65. },
            ));
        }
        let graph = Layout {
            direction: Direction::LeftToRight,
            density: Density::Normal,
            hierarchical: false,
            size: Size { w: 230., h: 100. },
            nodes: vec![],
            scopes: vec![],
            edges,
        };
        let stock = metrics(&graph, None, false);
        let requested = crate::metrics::preview_issues(&graph, 100);
        assert_eq!(requested.total, stock.crossings);
        assert_eq!(
            (requested.total, requested.items.len(), requested.omitted()),
            (40, MAX_PREVIEW_ISSUES, 8)
        );
        let PreviewIssue::WireCrossing { wires, focus } = requested.items[0] else {
            panic!("expected actual crossing geometry");
        };
        assert_eq!((&wires[0].id[..], &wires[1].id[..]), ("crossbar", "lane0"));
        assert_eq!(focus, Some(Point { x: 14., y: 40. }));
        assert_eq!(
            requested,
            crate::metrics::preview_issues(&graph, MAX_PREVIEW_ISSUES)
        );
    }
}
