//! Exact saved Group and Deduplicate edits with fresh live proof.
use super::super::{replace_saved_tabular, SavedTableTarget};
use super::*;
use crate::{Action, Node};

pub struct GroupingSavedStage<'a> {
    pub target: SavedTableTarget,
    pub selection: GroupingFormTargets<'a>,
}

/// One-shot saved edit: exact prior Action plus weak visit/lease pins, fresh
/// canonical selections. It does not retain a provider or resurrect old proof.
pub struct StagedSavedGrouping {
    visit: Weak<()>,
    lease: Weak<()>,
    target: SavedTableTarget,
    incumbent: Action,
    config: PreparedGrouping,
}

fn current_saved<'a>(
    draft: &'a WorkflowDraft,
    target: &SavedTableTarget,
    visit: &GroupingConsumerVisit,
) -> Result<&'a Action, GroupingApplyIssue> {
    use GroupingApplyIssue as E;
    draft
        .editor
        .check_target(&target.workflow, target.revision)?;
    let node = crate::all_nodes(draft.editor().document().body())
        .find(|node| node.id() == &target.node_id)
        .ok_or(E::TargetChanged)?;
    let Node::Action {
        action: action @ Action::Catalog(catalog),
        ..
    } = node
    else {
        return Err(E::OperationMismatch);
    };
    let expected = match visit.operation {
        NativeGroupingOperation::Group => GROUP_ID,
        NativeGroupingOperation::Deduplicate => DEDUPLICATE_ID,
    };
    if (action.id(), action.version()) != (expected, 1) {
        return Err(E::OperationMismatch);
    }
    // Reconfiguration keeps the original declared input identity. A new live
    // Define may issue different schema/column IDs, which must be selected
    // explicitly; the original wire is never interpreted as fresh proof.
    if catalog.bindings().inputs.get("table") != Some(&Input::Variable(visit.active.source.clone()))
    {
        return Err(E::TargetChanged);
    }
    Ok(action)
}

impl NativeSortSchemaAttachment {
    /// Requires an actual saved node on the current editable draft and the
    /// current deliberately installed Define/visit/lease. Explicit typed picks
    /// are validated from this proof only, never from old serialized refs.
    pub fn stage_saved_grouping_controls(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        request: GroupingSavedStage<'_>,
    ) -> Result<StagedSavedGrouping, GroupingApplyIssue> {
        let proof = self.grouping_schema(draft, session, visit, lease)?;
        let incumbent = current_saved(draft, &request.target, visit)?.clone();
        let targets = request.selection;
        let config = prepare_grouping_form(
            visit.operation,
            targets,
            draft.editor().document(),
            &visit.active.source,
            &proof,
        )?;
        Ok(StagedSavedGrouping {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.0.identity),
            target: request.target,
            incumbent,
            config,
        })
    }

    /// One operation-bound saved reconfiguration, not a public generic replace.
    /// No replacement binding/node may be supplied after Stage.
    pub fn apply_saved_grouping_controls(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        expected_target: &SavedTableTarget,
        staged: StagedSavedGrouping,
    ) -> Result<(), GroupingApplyIssue> {
        use GroupingApplyIssue as E;
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.0.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_target != &staged.target {
            return Err(E::TargetChanged);
        }
        if current_saved(draft, &staged.target, visit)? != &staged.incumbent {
            return Err(E::TargetChanged);
        }
        let (id, bindings) = {
            let proof = self.grouping_schema(draft, session, visit, lease)?;
            staged.config.review(
                visit.operation,
                draft.editor().document(),
                &visit.active.source,
                &proof,
            )?
        };
        let changed = replace_saved_tabular(
            draft,
            &staged.target.workflow,
            staged.target.revision,
            staged.target.node_id,
            staged.incumbent,
            id,
            bindings,
        )
        .map_err(E::Edit)?;
        if changed {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }
}
