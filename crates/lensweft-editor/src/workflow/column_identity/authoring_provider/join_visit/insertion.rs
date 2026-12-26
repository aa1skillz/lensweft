//! Closed native Join v1 insertion. A synthetic publication carries actual
//! current source/output identities; metadata, a serialized claim or a
//! result computed with other keys/destinations cannot grant this edit.
//! Cold Open and generic action creation remain refused.

use std::rc::{Rc, Weak};

use lensweft_catalog::Field;

use super::{
    JoinConsumerVisit, JoinDatasetError, JoinDatasetLease, JoinDatasetResultLease, JoinOptions,
    JoinSourceLease, NativeSortSchemaAttachment, SyntheticJoinRequest,
};
use crate::{
    workflow::{
        column_identity::authoring_provider::{
            predicate_visit::{apply_tabular_stage, check_gap, replace_saved_action},
            MetadataError,
        },
        group_join::{
            join::{
                encode_join_options, join_v1_fields, verify_join_draft, JoinDraft,
                JoinDraftLiterals, ID,
            },
            DraftIssue, RemainingProof,
        },
        DraftEditError, WorkflowDraft,
    },
    Action, Bindings, CatalogAction, EditError, Id, Input, InsertionSlot, Node,
};

#[derive(Debug, Eq, PartialEq)]
pub enum JoinApplyIssue {
    Authority(MetadataError),
    Dataset(JoinDatasetError),
    Draft(DraftIssue),
    TargetChanged,
    Edit(DraftEditError),
}

impl From<MetadataError> for JoinApplyIssue {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<EditError> for JoinApplyIssue {
    fn from(error: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(error))
    }
}

pub struct JoinInsertionStage<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub fields: [&'a Field; 7],
    pub action: SyntheticJoinRequest<'a>,
    pub publication: &'a JoinDatasetResultLease,
}

/// The same live publication proof used when resolving an already-staged
/// edit. These are all real, unforgeable provider receipts.
pub struct JoinInsertionApply<'a> {
    pub dataset: &'a JoinDatasetLease,
    pub publication: &'a JoinDatasetResultLease,
    pub expected_slot: &'a InsertionSlot,
    pub staged: StagedJoinInsertion,
}

/// Sealed exact native edit intent. Retaining a staged intent cannot keep the
/// visit, source lease, current dataset, or publication alive or current.
pub struct StagedJoinInsertion {
    visit: Weak<()>,
    source_lease: Weak<()>,
    dataset: Weak<()>,
    publication: Weak<()>,
    slot: InsertionSlot,
    node_id: Id,
    destinations: [Id; 2],
    literals: JoinDraftLiterals,
}

impl NativeSortSchemaAttachment {
    /// Stage an inert Join from a real publication on this exact current
    /// source pair and operation. No workflow mutation, new output issuance,
    /// or row values are written by Stage.
    pub fn stage_join_insertion(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinInsertionStage<'_>,
    ) -> Result<StagedJoinInsertion, JoinApplyIssue> {
        check_gap(draft, &request.slot, &request.node_id)?;
        self.review_join_insertion(
            draft,
            session,
            visit,
            lease,
            (request.fields, &request.action, request.publication),
        )?;
        let literals =
            encode_join_options(request.action.options).map_err(JoinApplyIssue::Draft)?;
        Ok(StagedJoinInsertion {
            visit: Rc::downgrade(&visit.live),
            source_lease: Rc::downgrade(&lease.identity),
            dataset: request.action.dataset.epoch.clone(),
            publication: request.publication.result_epoch.clone(),
            slot: request.slot,
            node_id: request.node_id,
            destinations: request.action.destinations.map(Clone::clone),
            literals,
        })
    }

    fn review_join_insertion(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        review: (
            [&Field; 7],
            &SyntheticJoinRequest<'_>,
            &JoinDatasetResultLease,
        ),
    ) -> Result<(), JoinApplyIssue> {
        let (fields, action, result) = review;
        let [left, right] = self.join_schemas(draft, session, visit, lease)?;
        // The old verifier still proves only metadata and must stay so.
        // Real published result authority is a separate, stronger gate.
        let remaining = verify_join_draft(
            draft.editor().document(),
            fields,
            JoinDraft {
                sources: visit.sources.each_ref(),
                destinations: action.destinations,
                current: [Some(&left), Some(&right)],
                options: action.options,
            },
        )
        .map_err(JoinApplyIssue::Draft)?;
        if remaining != RemainingProof::OutputColumnsAndRowSnapshot {
            return Err(JoinApplyIssue::Draft(DraftIssue::MissingOutputMetadata));
        }
        self.verify_join_publication(draft, session, visit, lease, action, result)
            .map_err(JoinApplyIssue::Dataset)
    }

    /// Apply the one sealed edit only after rechecking every live identity,
    /// the current target and exact published configuration. Use the existing
    /// detached Editor transaction and wire-cap guard; one Undo on success.
    /// Neither row values nor output IDs enter the workflow's persisted data.
    pub fn apply_join_insertion(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinInsertionApply<'_>,
    ) -> Result<(), JoinApplyIssue> {
        let JoinInsertionApply {
            dataset,
            publication,
            expected_slot,
            staged,
        } = request;
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !staged.source_lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(JoinApplyIssue::Authority(MetadataError::ForeignSession));
        }
        if !staged.dataset.ptr_eq(&dataset.epoch)
            || !staged.publication.ptr_eq(&publication.result_epoch)
            || !dataset.epoch.ptr_eq(&publication.input_epoch)
        {
            return Err(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset));
        }
        if expected_slot != &staged.slot {
            return Err(JoinApplyIssue::TargetChanged);
        }
        check_gap(draft, &staged.slot, &staged.node_id)?;
        let options: JoinOptions = staged.literals.options().map_err(JoinApplyIssue::Draft)?;
        let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
        self.review_join_insertion(
            draft,
            session,
            visit,
            lease,
            (
                fields,
                &SyntheticJoinRequest {
                    dataset,
                    destinations: staged.destinations.each_ref(),
                    options: &options,
                },
                publication,
            ),
        )?;
        let bindings = join_bindings(
            fields,
            &staged.literals,
            &visit.sources,
            &staged.destinations,
        )?;
        apply_tabular_stage(draft, staged.slot, staged.node_id, ID, bindings)
            .map_err(JoinApplyIssue::Edit)?;
        self.finish_tabular_edit(draft);
        Ok(())
    }
}

fn join_bindings(
    fields: [&Field; 7],
    literals: &JoinDraftLiterals,
    sources: &[Id; 2],
    destinations: &[Id; 2],
) -> Result<Bindings, JoinApplyIssue> {
    let [left, right, keys, mode, cardinality, table, unmatched] = fields;
    let (list, mode_text, cardinality_text) =
        literals.binding_payloads().map_err(JoinApplyIssue::Draft)?;
    Ok(Bindings {
        inputs: [
            (left.key.into(), Input::Variable(sources[0].clone())),
            (right.key.into(), Input::Variable(sources[1].clone())),
            (keys.key.into(), Input::Json(list)),
            (mode.key.into(), Input::Text(mode_text)),
            (cardinality.key.into(), Input::Text(cardinality_text)),
        ]
        .into(),
        outputs: [
            (table.key.into(), destinations[0].clone()),
            (unmatched.key.into(), destinations[1].clone()),
        ]
        .into(),
    })
}

use super::super::SavedTableTarget;

pub struct JoinSavedStage<'a> {
    pub target: SavedTableTarget,
    pub action: SyntheticJoinRequest<'a>,
    pub publication: &'a JoinDatasetResultLease,
}

pub struct JoinSavedApply<'a> {
    pub dataset: &'a JoinDatasetLease,
    pub publication: &'a JoinDatasetResultLease,
    pub expected_target: &'a SavedTableTarget,
    pub staged: StagedSavedJoin,
}

pub struct StagedSavedJoin {
    visit: Weak<()>,
    source_lease: Weak<()>,
    dataset: Weak<()>,
    publication: Weak<()>,
    target: SavedTableTarget,
    incumbent: Action,
    destinations: [Id; 2],
    literals: JoinDraftLiterals,
}

fn current_saved<'a>(
    draft: &'a WorkflowDraft,
    target: &SavedTableTarget,
    sources: &[Id; 2],
) -> Result<&'a Action, JoinApplyIssue> {
    draft
        .editor
        .check_target(&target.workflow, target.revision)?;
    let node = crate::all_nodes(draft.editor().document().body())
        .find(|node| node.id() == &target.node_id)
        .ok_or(JoinApplyIssue::TargetChanged)?;
    let Node::Action {
        action: action @ Action::Catalog(catalog),
        ..
    } = node
    else {
        return Err(JoinApplyIssue::TargetChanged);
    };
    let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
    if (action.id(), action.version()) != (ID, 1)
        || catalog.bindings().inputs.get(fields[0].key)
            != Some(&Input::Variable(sources[0].clone()))
        || catalog.bindings().inputs.get(fields[1].key)
            != Some(&Input::Variable(sources[1].clone()))
    {
        return Err(JoinApplyIssue::TargetChanged);
    }
    Ok(action)
}

impl NativeSortSchemaAttachment {
    /// A new live pair and exact newly published synthetic result are required;
    /// persisted keys cannot stand in for either proof. Same ordered declared sources only.
    pub fn stage_saved_join(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinSavedStage<'_>,
    ) -> Result<StagedSavedJoin, JoinApplyIssue> {
        let incumbent = current_saved(draft, &request.target, &visit.sources)?.clone();
        let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
        self.review_join_insertion(
            draft,
            session,
            visit,
            lease,
            (fields, &request.action, request.publication),
        )?;
        let literals =
            encode_join_options(request.action.options).map_err(JoinApplyIssue::Draft)?;
        Ok(StagedSavedJoin {
            visit: Rc::downgrade(&visit.live),
            source_lease: Rc::downgrade(&lease.identity),
            dataset: request.action.dataset.epoch.clone(),
            publication: request.publication.result_epoch.clone(),
            target: request.target,
            incumbent,
            destinations: request.action.destinations.map(Clone::clone),
            literals,
        })
    }

    /// Apply only the sealed prior target and fresh exact paired publication.
    pub fn apply_saved_join(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinSavedApply<'_>,
    ) -> Result<(), JoinApplyIssue> {
        let JoinSavedApply {
            dataset,
            publication,
            expected_target,
            staged,
        } = request;
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !staged.source_lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if !staged.dataset.ptr_eq(&dataset.epoch)
            || !staged.publication.ptr_eq(&publication.result_epoch)
            || !dataset.epoch.ptr_eq(&publication.input_epoch)
        {
            return Err(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset));
        }
        if expected_target != &staged.target
            || current_saved(draft, &staged.target, &visit.sources)? != &staged.incumbent
        {
            return Err(JoinApplyIssue::TargetChanged);
        }
        let options = staged.literals.options().map_err(JoinApplyIssue::Draft)?;
        let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
        self.review_join_insertion(
            draft,
            session,
            visit,
            lease,
            (
                fields,
                &SyntheticJoinRequest {
                    dataset,
                    destinations: staged.destinations.each_ref(),
                    options: &options,
                },
                publication,
            ),
        )?;
        let bindings = join_bindings(
            fields,
            &staged.literals,
            &visit.sources,
            &staged.destinations,
        )?;
        let action = Action::Catalog(Box::new(CatalogAction {
            id: ID,
            version: 1,
            bindings,
            text_parts: None,
            sort_columns: None,
        }));
        let changed = replace_saved_action(
            draft,
            &staged.target.workflow,
            staged.target.revision,
            staged.target.node_id,
            staged.incumbent,
            action,
        )
        .map_err(JoinApplyIssue::Edit)?;
        if changed {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }
}
