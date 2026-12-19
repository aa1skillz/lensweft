//! Geometry for existing Editor insertion targets in a read-only Flowchart preview.
//! This does not create a slot, execute a command, or assign a hit area.
use crate::{Edge, FlowView, Kind, Layout, PlacedNode, Role, Step};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IfArm {
    Then,
    Else,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchScope<'ast> {
    pub controlling_if: &'ast str,
    pub arm: IfArm,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GapGeometry<'view> {
    Connector(&'view Edge),
    EmptyBranch(&'view PlacedNode),
}

/// A comparison key for the host's existing Sequence::target(ordinal).
/// The host still owns exact workflow/revision matching, area fit, and command refusal.
#[derive(Clone, Debug, PartialEq)]
pub struct GapAnchor<'ast, 'view> {
    pub scope: Vec<BranchScope<'ast>>,
    pub ordinal: usize,
    pub left: Option<&'ast str>,
    pub right: Option<&'ast str>,
    pub geometry: GapGeometry<'view>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapProjectionError {
    /// More kinds exist in the independent engine fixtures than in the current Editor host.
    UnsupportedShape,
    /// Refuse to reuse identities or infer an insertion region from mismatched geometry.
    IncompatibleProjection,
}

#[derive(Clone, Copy)]
enum SequenceBoundary<'ast> {
    Root,
    Branch(BranchScope<'ast>),
}

struct Index<'view> {
    nodes: BTreeMap<&'view str, &'view PlacedNode>,
    wires: BTreeMap<(&'view str, &'view str, &'static str), &'view Edge>,
}
impl<'view> Index<'view> {
    fn new(view: &'view Layout) -> Result<Self, GapProjectionError> {
        let mut nodes = BTreeMap::new();
        for n in &view.nodes {
            if nodes.insert(n.id.as_str(), n).is_some() {
                return Err(GapProjectionError::IncompatibleProjection);
            }
        }
        let mut wires = BTreeMap::new();
        for e in &view.edges {
            if wires
                .insert((e.from.as_str(), e.to.as_str(), e.kind), e)
                .is_some()
            {
                return Err(GapProjectionError::IncompatibleProjection);
            }
        }
        Ok(Self { nodes, wires })
    }

    fn node(&self, id: &str) -> Result<&'view PlacedNode, GapProjectionError> {
        self.nodes
            .get(id)
            .copied()
            .ok_or(GapProjectionError::IncompatibleProjection)
    }

    fn authored_node(&self, step: &Step) -> Result<&'view PlacedNode, GapProjectionError> {
        let n = self.node(&step.id)?;
        match (&step.kind, n.role, n.kind) {
            (Kind::Action, Role::Action, "action")
            | (Kind::If { .. }, Role::Head | Role::Collapsed, "if") => Ok(n),
            _ => Err(GapProjectionError::IncompatibleProjection),
        }
    }

    fn exit(&self, step: &Step) -> Result<&'view str, GapProjectionError> {
        let node = self.authored_node(step)?;
        if node.role == Role::Head {
            let join = self.node(&format!("join:{}", step.id))?;
            if join.role != Role::Join {
                return Err(GapProjectionError::IncompatibleProjection);
            }
            Ok(&join.id)
        } else {
            Ok(&node.id)
        }
    }

    fn end(&self, id: &str) -> Result<&'view str, GapProjectionError> {
        let n = self.node(id)?;
        if n.role == Role::End {
            Ok(&n.id)
        } else {
            Err(GapProjectionError::IncompatibleProjection)
        }
    }

    fn collect<'ast>(
        &self,
        body: &'ast FlowView,
        boundary: SequenceBoundary<'ast>,
        scope: &mut Vec<BranchScope<'ast>>,
        out: &mut Vec<GapAnchor<'ast, 'view>>,
    ) -> Result<(), GapProjectionError> {
        if body.is_empty()
            && let SequenceBoundary::Branch(branch) = boundary
        {
            let key = match branch.arm {
                IfArm::Then => "then",
                IfArm::Else => "else",
            };
            let empty = self.node(&format!("empty:{}:{key}", branch.controlling_if))?;
            let join = self.node(&format!("join:{}", branch.controlling_if))?;
            if empty.role != Role::Empty
                || join.role != Role::Join
                || !self
                    .wires
                    .contains_key(&(branch.controlling_if, empty.id.as_str(), "branch"))
                || !self
                    .wires
                    .contains_key(&(empty.id.as_str(), join.id.as_str(), "merge"))
            {
                return Err(GapProjectionError::IncompatibleProjection);
            }
            out.push(GapAnchor {
                scope: scope.clone(),
                ordinal: 0,
                left: None,
                right: None,
                geometry: GapGeometry::EmptyBranch(empty),
            });
            return Ok(());
        }

        for ordinal in 0..=body.len() {
            let left = ordinal.checked_sub(1).and_then(|i| body.get(i));
            let right = body.get(ordinal);
            let from = match (left, boundary) {
                (Some(node), _) => self.exit(node)?,
                (None, SequenceBoundary::Root) => self.end("__start")?,
                (None, SequenceBoundary::Branch(b)) => &self.node(b.controlling_if)?.id,
            };
            let to = match (right, boundary) {
                (Some(node), _) => &self.authored_node(node)?.id,
                (None, SequenceBoundary::Root) => self.end("__end")?,
                (None, SequenceBoundary::Branch(b)) => {
                    let join = self.node(&format!("join:{}", b.controlling_if))?;
                    if join.role != Role::Join {
                        return Err(GapProjectionError::IncompatibleProjection);
                    }
                    &join.id
                }
            };
            let kind = match boundary {
                SequenceBoundary::Branch(_) if left.is_none() => "branch",
                SequenceBoundary::Branch(_) if right.is_none() => "merge",
                _ => "seq",
            };
            let wire = *self
                .wires
                .get(&(from, to, kind))
                .ok_or(GapProjectionError::IncompatibleProjection)?;
            out.push(GapAnchor {
                scope: scope.clone(),
                ordinal,
                left: left.map(|n| n.id.as_str()),
                right: right.map(|n| n.id.as_str()),
                geometry: GapGeometry::Connector(wire),
            });

            if let Some(n) = right
                && let Kind::If {
                    then_body,
                    else_body,
                } = &n.kind
                && self.authored_node(n)?.role != Role::Collapsed
            {
                for (arm, body) in [(IfArm::Then, then_body), (IfArm::Else, else_body)] {
                    let entry = BranchScope {
                        controlling_if: &n.id,
                        arm,
                    };
                    scope.push(entry);
                    self.collect(body, SequenceBoundary::Branch(entry), scope, out)?;
                    scope.pop();
                }
            }
        }
        Ok(())
    }
}
fn validate<'a>(body: &'a FlowView, ids: &mut BTreeSet<&'a str>) -> Result<(), GapProjectionError> {
    for node in body {
        if !ids.insert(&node.id) {
            return Err(GapProjectionError::IncompatibleProjection);
        }
        match &node.kind {
            Kind::Action => (),
            Kind::If {
                then_body,
                else_body,
            } => {
                validate(then_body, ids)?;
                validate(else_body, ids)?;
            }
            _ => return Err(GapProjectionError::UnsupportedShape),
        }
    }
    Ok(())
}

/// Map already-authored Action/If sequences to their exact installed connector
/// or empty branch geometry, in the current Studio Graph insertion order.
/// Unsupported branch types or unmatched geometry fail closed, never inventing a gap.
pub fn authored_insertion_geometry<'ast, 'view>(
    body: &'ast FlowView,
    view: &'view Layout,
) -> Result<Vec<GapAnchor<'ast, 'view>>, GapProjectionError> {
    validate(body, &mut BTreeSet::new())?;
    let index = Index::new(view)?;
    let mut out = Vec::new();
    index.collect(body, SequenceBoundary::Root, &mut Vec::new(), &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pinned::FixedPosition;
    use crate::projection::{ProjectionMode, project};
    use crate::{Density, Direction, LayoutOpts, OracleText, Point, layout};

    fn action(id: &str) -> Step {
        Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        }
    }
    fn conditional(id: &str, then_body: Vec<Step>, else_body: Vec<Step>) -> Step {
        Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::If {
                then_body,
                else_body,
            },
        }
    }
    fn fmt(rows: &[GapAnchor<'_, '_>]) -> Vec<String> {
        rows.iter()
            .map(|gap| {
                let arms = gap
                    .scope
                    .iter()
                    .map(|s| format!("{}:{:?}", s.controlling_if, s.arm))
                    .collect::<Vec<_>>();
                format!(
                    "{}/{}:{}|{}",
                    arms.join("/"),
                    gap.ordinal,
                    gap.left.unwrap_or("-"),
                    gap.right.unwrap_or("-")
                )
            })
            .collect()
    }

    #[test]
    fn existing_studio_sample_has_identical_all_seven_authored_slots_in_both_directions() {
        // The exact canonical host stock Draft::sample ids and Graph test's existing 7-gap contract.
        let steps = [
            action("intake"),
            conditional(
                "intake_valid",
                vec![action("accepted")],
                vec![action("review")],
            ),
        ];
        let expected = [
            "/0:-|intake",
            "/1:intake|intake_valid",
            "intake_valid:Then/0:-|accepted",
            "intake_valid:Then/1:accepted|-",
            "intake_valid:Else/0:-|review",
            "intake_valid:Else/1:review|-",
            "/2:intake_valid|-",
        ];
        for dir in [Direction::TopToBottom, Direction::LeftToRight] {
            let opts = LayoutOpts {
                dir,
                density: Density::Compact,
                ..LayoutOpts::default()
            };
            let view = layout(&steps, &opts, &OracleText);
            let actual = authored_insertion_geometry(&steps, &view).unwrap();
            assert_eq!(fmt(&actual), expected);
            let [_, _, first_then, last_then, _, _, final_root] = actual.as_slice() else {
                unreachable!()
            };
            let GapGeometry::Connector(first) = first_then.geometry else {
                unreachable!()
            };
            assert_eq!(
                (&first.from[..], &first.to[..], first.kind),
                ("intake_valid", "accepted", "branch")
            );
            let GapGeometry::Connector(last) = last_then.geometry else {
                unreachable!()
            };
            assert_eq!(
                (&last.from[..], &last.to[..], last.kind),
                ("accepted", "join:intake_valid", "merge")
            );
            let GapGeometry::Connector(tail) = final_root.geometry else {
                unreachable!()
            };
            assert_eq!(final_root.left, Some("intake_valid")); // the semantic left anchor is NOT the join
            assert_eq!(
                (&tail.from[..], &tail.to[..], tail.kind),
                ("join:intake_valid", "__end", "seq")
            );
        }
    }

    #[test]
    fn nested_empty_else_is_one_actual_target_and_pin_geometry_is_read_only() {
        let steps = [
            conditional(
                "outer",
                vec![conditional("nested", vec![action("yes")], vec![])],
                vec![action("alternate")],
            ),
            action("finish"),
        ];
        let pins = BTreeMap::from([(
            "alternate".into(),
            FixedPosition {
                pinned: true,
                point: Point { x: 405., y: 140. },
            },
        )]);
        let view = project(
            &steps,
            &LayoutOpts::default(),
            &OracleText,
            &pins,
            ProjectionMode::Selected { viewport: None },
        )
        .unwrap();
        let before = view.clone();
        let rows = authored_insertion_geometry(&steps, &view.geometry.layout).unwrap();
        let key = [
            BranchScope {
                controlling_if: "outer",
                arm: IfArm::Then,
            },
            BranchScope {
                controlling_if: "nested",
                arm: IfArm::Else,
            },
        ];
        let mut scoped = rows.iter().filter(|row| row.scope == key);
        let empty = scoped.next().expect("one empty Else target");
        assert!(scoped.next().is_none());
        assert_eq!((empty.ordinal, empty.left, empty.right), (0, None, None));
        let GapGeometry::EmptyBranch(n) = empty.geometry else {
            panic!("expected actual empty branch placeholder");
        };
        assert_eq!(n.id, "empty:nested:else");
        assert!(n.bounds.w > 0. && n.bounds.h > 0.);
        assert!(rows.iter().any(|r|matches!(r.geometry,GapGeometry::Connector(w) if view.geometry.rerouted.contains(&w.id))));
        assert_eq!(view, before);
    }

    #[test]
    fn closed_and_empty_sequences_retain_only_actual_targets() {
        let steps = [conditional("parent", vec![action("hidden")], vec![])];
        let opts = LayoutOpts {
            collapsed: ["parent".into()].into_iter().collect(),
            ..LayoutOpts::default()
        };
        let collapsed = layout(&steps, &opts, &OracleText);
        let actual = authored_insertion_geometry(&steps, &collapsed).unwrap();
        assert_eq!(fmt(&actual), ["/0:-|parent", "/1:parent|-"]);
        let empty = layout(&[], &LayoutOpts::default(), &OracleText);
        let anchors = authored_insertion_geometry(&[], &empty).unwrap();
        assert_eq!(fmt(&anchors), ["/0:-|-"]);
        assert!(
            matches!(anchors[0].geometry,GapGeometry::Connector(w) if w.from=="__start" &&w.to=="__end")
        );
    }

    #[test]
    fn stale_topology_and_engine_only_shapes_cannot_create_editor_gap_candidates() {
        let actual = [action("a"), action("b")];
        let view = layout(&actual, &LayoutOpts::default(), &OracleText);
        assert!(authored_insertion_geometry(&actual, &view).is_ok());
        assert_eq!(
            authored_insertion_geometry(&[action("b"), action("a")], &view),
            Err(GapProjectionError::IncompatibleProjection)
        );
        let unsupported = [Step {
            id: "loop".into(),
            label: "Loop".into(),
            kind: Kind::While(vec![action("inside")]),
        }];
        let loop_view = layout(&unsupported, &LayoutOpts::default(), &OracleText);
        assert_eq!(
            authored_insertion_geometry(&unsupported, &loop_view),
            Err(GapProjectionError::UnsupportedShape)
        );
    }
}
