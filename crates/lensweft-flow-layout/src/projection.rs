//! Read-only layout engine entry point for a future canonical Flowchart renderer.
//! Workflow records, cache invalidation tokens, persistence and camera remain caller-owned.
use crate::metrics::{self, Metrics};
use crate::pinned::{self, FixedLayout, FixedPosition};
use crate::routing::{self, RouteRepair};
use crate::smart::{self, Arrangement, Choice, Lock, PreviousView};
use crate::{FlowView, LayoutOpts, Size, TextMeasure, layout};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    InvalidViewport,
    MissingSmartIdentity,
}

/// Pass a real caller-computed identity covering visible AST/options/text measurement.
#[derive(Clone, Copy, Debug)]
pub enum ProjectionMode<'a> {
    /// Render the direction and density explicitly supplied in LayoutOpts.
    Selected { viewport: Option<Size> },
    /// Rank authored content first; projection then applies pins and repairs wires.
    Smart {
        viewport: Size,
        identity: &'a str,
        locked: Lock,
        previous: Option<&'a SmartState>,
        /// A deliberate recompute (e.g. existing Reset) drops prior hysteresis.
        force: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SmartState {
    identity: String,
    locked: Lock,
    evaluated_view: Size,
    arrangement: Arrangement,
}
impl SmartState {
    pub fn arrangement(&self) -> Arrangement {
        self.arrangement
    }
    pub fn evaluated_view(&self) -> Size {
        self.evaluated_view
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum SmartSelection {
    Ranked {
        state: SmartState,
        choice: Choice,
    },
    /// Kept without ranking. Carries no invented scores.
    Reused {
        state: SmartState,
    },
}
impl SmartSelection {
    pub fn state(&self) -> &SmartState {
        match self {
            Self::Ranked { state, .. } | Self::Reused { state } => state,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub geometry: FixedLayout,
    /// See unresolved wire IDs here when bounded repair is unsafe/impossible.
    pub route_repair: RouteRepair,
    /// Full final geometry metrics, not the earlier unpinned Smart candidate score.
    pub final_metrics: Metrics,
    pub smart: Option<SmartSelection>,
}
pub use crate::pinned_labels::BranchLabelRepair;
use crate::preview_issues::PreviewIssues;

impl Projection {
    /// Inspect the current non-persistent geometry, even after branch label repair. Counts remain exact at any witness limit.
    pub fn preview_issues(&self, limit: usize) -> PreviewIssues<'_> {
        metrics::preview_issues(&self.geometry.layout, limit)
    }

    /// Opt in for a pinned Flowchart presentation. Preserve exact wire geometry,
    /// unpinned results and clean label coordinates; report any unresolved obscuration.
    pub fn resolve_pinned_branch_labels(&mut self) -> BranchLabelRepair {
        let outcome =
            crate::pinned_labels::resolve(&mut self.geometry, self.final_metrics.label_collisions);
        self.final_metrics.label_collisions = outcome.after;
        outcome
    }

    pub fn arrangement(&self) -> Arrangement {
        Arrangement {
            direction: self.geometry.layout.direction,
            density: self.geometry.layout.density,
        }
    }
}

fn valid_view(view: Size) -> bool {
    view.w.is_finite() && view.h.is_finite() && view.w >= 1. && view.h >= 1.
}

/// Compose exact measured geometry, retained positions and conservative routing.
/// No persistent write, renderer, Runtime, Undo or camera projection is performed here.
pub fn project(
    body: &FlowView,
    options: &LayoutOpts,
    text: &dyn TextMeasure,
    positions: &BTreeMap<String, FixedPosition>,
    mode: ProjectionMode<'_>,
) -> Result<Projection, ProjectionError> {
    let mut chosen_geometry = None;
    let (viewport, selection) = match mode {
        ProjectionMode::Selected { viewport } => {
            if viewport.is_some_and(|v| !valid_view(v)) {
                return Err(ProjectionError::InvalidViewport);
            }
            (viewport, None)
        }
        ProjectionMode::Smart {
            viewport,
            identity,
            locked,
            previous,
            force,
        } => {
            if !valid_view(viewport) {
                return Err(ProjectionError::InvalidViewport);
            }
            if identity.is_empty() {
                return Err(ProjectionError::MissingSmartIdentity);
            }
            let selection = match previous {
                Some(prev)
                    if !force
                        && prev.locked == locked
                        && !smart::needs_reevaluation(
                            Some(PreviousView {
                                signature: &prev.identity,
                                size: prev.evaluated_view,
                            }),
                            identity,
                            viewport,
                        ) =>
                {
                    SmartSelection::Reused {
                        state: prev.clone(),
                    }
                }
                _ => {
                    let known = if force {
                        None
                    } else {
                        previous.map(SmartState::arrangement)
                    };
                    let (choice, measured) =
                        smart::choose_with_geometry(body, viewport, options, locked, known, text);
                    chosen_geometry = Some(measured);
                    let state = SmartState {
                        identity: identity.into(),
                        locked,
                        evaluated_view: viewport,
                        arrangement: choice.selected,
                    };
                    SmartSelection::Ranked { state, choice }
                }
            };
            (Some(viewport), Some(selection))
        }
    };
    let measured = chosen_geometry.unwrap_or_else(|| {
        if let Some(selection) = &selection {
            let arrangement = selection.state().arrangement();
            let resolved = LayoutOpts {
                dir: arrangement.direction,
                density: arrangement.density,
                ..options.clone()
            };
            layout(body, &resolved, text)
        } else {
            layout(body, options, text)
        }
    });
    let mut geometry = pinned::apply_fixed(measured, positions);
    let route_repair = routing::repair_obstructed_wires(&mut geometry);
    let final_metrics = metrics::metrics(&geometry.layout, viewport, false);
    Ok(Projection {
        geometry,
        route_repair,
        final_metrics,
        smart: selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Density, Direction, Kind, OracleText, Step};
    fn body() -> Vec<Step> {
        let a = |id: &str| Step {
            id: id.into(),
            label: id.into(),
            kind: Kind::Action,
        };
        vec![
            Step {
                id: "conditional".into(),
                label: "Check source".into(),
                kind: Kind::If {
                    then_body: vec![a("then-first"), a("then-second")],
                    else_body: vec![a("else-first")],
                },
            },
            a("next"),
        ]
    }

    #[test]
    fn smart_resize_threshold_compares_last_measured_not_last_seen_size() {
        let body = body();
        let options = LayoutOpts::default();
        let project_at = |w, previous| {
            project(
                &body,
                &options,
                &OracleText,
                &BTreeMap::new(),
                ProjectionMode::Smart {
                    viewport: Size { w, h: 750. },
                    identity: "exact-a",
                    locked: Lock::default(),
                    previous,
                    force: false,
                },
            )
            .unwrap()
        };
        let first = project_at(1000., None);
        let first_state = first.smart.as_ref().unwrap().state();
        assert!(matches!(first.smart, Some(SmartSelection::Ranked { .. })));
        let retained = project_at(1200., Some(first_state));
        let retained_state = retained.smart.as_ref().unwrap().state();
        assert!(matches!(
            retained.smart,
            Some(SmartSelection::Reused { .. })
        ));
        assert_eq!(retained_state.evaluated_view().w, 1000.);
        assert_eq!(retained.arrangement(), first.arrangement());
        let rechecked = project_at(1201., Some(retained_state));
        assert!(matches!(
            rechecked.smart,
            Some(SmartSelection::Ranked { .. })
        ));
        assert_eq!(
            rechecked.smart.as_ref().unwrap().state().evaluated_view().w,
            1201.
        );
    }

    #[test]
    fn explicit_locks_force_and_identity_bound_cached_rank() {
        let body = body();
        let options = LayoutOpts::default();
        let project_in = |identity, locked, previous, force| {
            project(
                &body,
                &options,
                &OracleText,
                &BTreeMap::new(),
                ProjectionMode::Smart {
                    viewport: Size { w: 1140., h: 810. },
                    identity,
                    locked,
                    previous,
                    force,
                },
            )
            .unwrap()
        };
        let left = Lock {
            direction: Some(Direction::LeftToRight),
            density: Some(Density::Spacious),
        };
        let dense = Lock {
            direction: Some(Direction::TopToBottom),
            density: Some(Density::Compact),
        };
        let first = project_in("a", left, None, false);
        let old = first.smart.as_ref().unwrap().state();
        assert_eq!(first.arrangement().density, Density::Spacious);
        for second in [
            project_in("a", dense, Some(old), false),
            project_in("b", left, Some(old), false),
            project_in("a", left, Some(old), true),
        ] {
            assert!(matches!(second.smart, Some(SmartSelection::Ranked { .. })));
        }
        let switched = project_in("a", dense, Some(old), false);
        assert_eq!(
            switched.arrangement(),
            Arrangement {
                direction: Direction::TopToBottom,
                density: Density::Compact
            }
        );
        let second = project_in("a", left, Some(old), false);
        assert_eq!(second.geometry, first.geometry);
    }

    #[test]
    fn explicit_and_smart_do_not_synthesize_values_for_invalid_view() {
        let options = LayoutOpts::default();
        let run = |mode| project(&[], &options, &OracleText, &BTreeMap::new(), mode);
        assert_eq!(
            run(ProjectionMode::Selected {
                viewport: Some(Size {
                    w: f64::NAN,
                    h: 810.
                })
            }),
            Err(ProjectionError::InvalidViewport)
        );
        assert_eq!(
            run(ProjectionMode::Smart {
                viewport: Size { w: 1000., h: 0. },
                identity: "session",
                locked: Lock::default(),
                previous: None,
                force: false
            }),
            Err(ProjectionError::InvalidViewport)
        );
        assert_eq!(
            run(ProjectionMode::Smart {
                viewport: Size { w: 1000., h: 810. },
                identity: "",
                locked: Lock::default(),
                previous: None,
                force: false
            }),
            Err(ProjectionError::MissingSmartIdentity)
        );
        let manual = run(ProjectionMode::Selected { viewport: None }).unwrap();
        assert_eq!(manual.smart, None);
        assert_eq!(manual.final_metrics.view, None);
    }
}
