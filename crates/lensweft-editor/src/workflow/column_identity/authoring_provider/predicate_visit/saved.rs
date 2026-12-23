//! Saved live-draft predicate reconfiguration; prior wire never confers proof.
use super::*;
use crate::{Input, Node};

/// Exact saved node rather than an insertion gap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedTableTarget {
    pub workflow: Id,
    pub revision: u64,
    pub node_id: Id,
}

pub struct PredicateSavedStage<'a> {
    pub target: SavedTableTarget,
    pub targets: PredicateTargets<'a>,
    pub clauses: &'a [PredicateColumnClause<'a>],
}

pub struct StagedSavedPredicate {
    visit: Weak<()>,
    lease: Weak<()>,
    target: SavedTableTarget,
    incumbent: Action,
    prepared: Prepared,
}

fn current_saved<'a>(
    draft: &'a WorkflowDraft,
    target: &SavedTableTarget,
    visit: &PredicateConsumerVisit,
) -> Result<&'a Action, PredicateApplyIssue> {
    use PredicateApplyIssue as E;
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
        NativePredicateOperation::Filter => FILTER_ID,
        NativePredicateOperation::Validate => VALIDATE_ID,
    };
    if (action.id(), action.version()) != (expected, 1) {
        return Err(E::OperationMismatch);
    }
    if catalog.bindings().inputs.get("table") != Some(&Input::Variable(visit.active.source.clone()))
    {
        return Err(E::TargetChanged);
    }
    Ok(action)
}

impl NativeSortSchemaAttachment {
    /// Requires a current editable saved node and current explicit native Define,
    /// visit and exact lease. Old serialized clauses cannot refresh this proof.
    pub fn stage_saved_predicate_controls(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &PredicateConsumerVisit,
        lease: &PredicateSchemaLease,
        request: PredicateSavedStage<'_>,
    ) -> Result<StagedSavedPredicate, PredicateApplyIssue> {
        let proof = self.predicate_schema(draft, session, visit, lease)?;
        let incumbent = current_saved(draft, &request.target, visit)?.clone();
        let targets = request.targets;
        let prepared = prepare_predicate(draft, visit, &proof, targets, request.clauses)?;
        Ok(StagedSavedPredicate {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.identity),
            target: request.target,
            incumbent,
            prepared,
        })
    }

    /// Reborrow current proof, verify the exact incumbent, then commit one Undo.
    pub fn apply_saved_predicate_controls(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &PredicateConsumerVisit,
        lease: &PredicateSchemaLease,
        expected_target: &SavedTableTarget,
        staged: StagedSavedPredicate,
    ) -> Result<(), PredicateApplyIssue> {
        use PredicateApplyIssue as E;
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_target != &staged.target
            || current_saved(draft, &staged.target, visit)? != &staged.incumbent
        {
            return Err(E::TargetChanged);
        }
        let (id, bindings) = {
            let proof = self.predicate_schema(draft, session, visit, lease)?;
            review_predicate(draft, visit, &proof, &staged.prepared)?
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
