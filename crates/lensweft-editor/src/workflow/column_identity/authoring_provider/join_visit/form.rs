//! Reusable typed native Join form seam, without a generic Factory or data
//! authority. A real synthetic dataset lease must already exist on the live
//! dual-source issuer. Metadata-only Define cannot make the form eligible.

use std::rc::{Rc, Weak};

use lensweft_catalog::Field;

use super::{
    JoinApplyIssue, JoinConsumerVisit, JoinDatasetError, JoinDatasetLease, JoinDatasetResultLease,
    JoinInsertionStage, JoinSavedStage, JoinSourceLease, NativeSortSchemaAttachment,
    StagedJoinInsertion, StagedSavedJoin, SyntheticJoinRequest,
};
use crate::{
    workflow::{
        column_identity::ColumnRef,
        group_join::{
            join::{join_v1_fields, prepare_join_refs, JoinOptions, CARDINALITY, MODE},
            DraftIssue,
        },
        WorkflowDraft,
    },
    Id, InsertionSlot,
};

/// Paintable choice, with a real issued ref and display-only caption.
/// Neither the choice nor caption constitutes authority.
pub struct JoinFormColumnChoice {
    column: ColumnRef,
    caption: String,
}

impl JoinFormColumnChoice {
    pub fn column(&self) -> &ColumnRef {
        &self.column
    }

    pub fn caption(&self) -> &str {
        &self.caption
    }
}

/// Exact form field roles and available choices from a genuine current pair.
/// Hosts may render localized labels, search captions or show duplicate-name
/// disambiguators, but selection values must stay the exact stable refs/IDs.
pub struct JoinFormChoices {
    fields: [&'static Field; 7],
    sources: [Id; 2],
    columns: [Vec<JoinFormColumnChoice>; 2],
    destinations: [Vec<Id>; 2],
}

impl JoinFormChoices {
    pub fn fields(&self) -> [&'static Field; 7] {
        self.fields
    }

    pub fn sources(&self) -> [&Id; 2] {
        self.sources.each_ref()
    }

    pub fn columns(&self) -> [&[JoinFormColumnChoice]; 2] {
        self.columns.each_ref().map(Vec::as_slice)
    }

    pub fn destinations(&self) -> [&[Id]; 2] {
        self.destinations.each_ref().map(Vec::as_slice)
    }

    /// The two approved fields are closed literal selections, not expressions
    /// or user-editable wire. Tokens come from the canonical Join codec.
    pub fn mode(&self) -> &'static str {
        MODE
    }

    pub fn cardinality(&self) -> &'static str {
        CARDINALITY
    }
}

pub struct JoinFormSelection<'a> {
    pub dataset: &'a JoinDatasetLease,
    pub ordered_pairs: &'a [(ColumnRef, ColumnRef)],
    pub destinations: [&'a Id; 2],
}

/// The selected form is sealed to exact visit, exact lease and dataset epoch.
/// Captions, copied refs or even an unchanged replacement pair cannot revive it.
pub struct PreparedJoinForm {
    visit: Weak<()>,
    lease: Weak<()>,
    dataset: Weak<()>,
    destinations: [Id; 2],
    options: JoinOptions,
}

impl PreparedJoinForm {
    fn request<'a>(&'a self, dataset: &'a JoinDatasetLease) -> SyntheticJoinRequest<'a> {
        SyntheticJoinRequest {
            dataset,
            destinations: self.destinations.each_ref(),
            options: &self.options,
        }
    }
}

pub struct JoinFormStage<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub dataset: &'a JoinDatasetLease,
    pub prepared: &'a PreparedJoinForm,
    pub publication: &'a JoinDatasetResultLease,
}

use super::super::SavedTableTarget;
pub struct JoinSavedFormStage<'a> {
    pub target: SavedTableTarget,
    pub dataset: &'a JoinDatasetLease,
    pub prepared: &'a PreparedJoinForm,
    pub publication: &'a JoinDatasetResultLease,
}

impl NativeSortSchemaAttachment {
    /// Obtain UI-safe choices only after the genuine synthetic pair was
    /// ingested by its authorized owner. Do not infer rows from metadata.
    pub fn join_form_choices(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
    ) -> Result<JoinFormChoices, JoinApplyIssue> {
        self.verify_join_dataset(draft, session, visit, lease, dataset)
            .map_err(JoinApplyIssue::Dataset)?;
        let [left, right] = self.join_schemas(draft, session, visit, lease)?;
        let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
        let choices = |schema: &crate::workflow::column_identity::AuthenticatedSchema<'_>| {
            Ok::<_, JoinApplyIssue>(
                schema
                    .text_column_choices()
                    .map_err(|error| JoinApplyIssue::Draft(DraftIssue::Provider(error)))?
                    .into_iter()
                    .map(|choice| JoinFormColumnChoice {
                        column: choice.reference().clone(),
                        caption: choice.caption().to_owned(),
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let columns = [choices(&left)?, choices(&right)?];
        if columns.iter().any(Vec::is_empty) {
            return Err(JoinApplyIssue::Draft(DraftIssue::KeyCount));
        }
        let destinations = [fields[5], fields[6]].map(|field| {
            draft
                .editor()
                .document()
                .variables()
                .iter()
                .filter(|variable| {
                    !visit.sources.contains(&variable.id)
                        && variable.validate_reference(field).is_ok()
                })
                .map(|variable| variable.id.clone())
                .collect::<Vec<_>>()
        });
        if !destinations[0]
            .iter()
            .any(|left| destinations[1].iter().any(|right| right != left))
        {
            return Err(JoinApplyIssue::Draft(DraftIssue::Destination));
        }
        Ok(JoinFormChoices {
            fields,
            sources: visit.sources.clone(),
            columns,
            destinations,
        })
    }

    /// Prepare ordered stable-ref pairs from painted controls, not raw JSON.
    /// Every choice is reauthenticated on each side, both distinct writable
    /// destinations rechecked, and canonical bounded literal grammar reused.
    pub fn prepare_join_form(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        selection: JoinFormSelection<'_>,
    ) -> Result<PreparedJoinForm, JoinApplyIssue> {
        self.verify_join_dataset(draft, session, visit, lease, selection.dataset)
            .map_err(JoinApplyIssue::Dataset)?;
        let [left, right] = self.join_schemas(draft, session, visit, lease)?;
        let fields = join_v1_fields().ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?;
        let options = prepare_join_refs(
            draft.editor().document(),
            fields,
            visit.sources.each_ref(),
            selection.destinations,
            [&left, &right],
            selection.ordered_pairs.iter().map(|(a, b)| (a, b)),
        )
        .map_err(JoinApplyIssue::Draft)?;
        Ok(PreparedJoinForm {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            dataset: selection.dataset.epoch.clone(),
            destinations: selection.destinations.map(Clone::clone),
            options,
        })
    }

    fn require_prepared_join_form(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
        prepared: &PreparedJoinForm,
    ) -> Result<(), JoinApplyIssue> {
        if !prepared.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !prepared.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(JoinApplyIssue::Authority(
                super::MetadataError::ForeignSession,
            ));
        }
        if !prepared.dataset.ptr_eq(&dataset.epoch) {
            return Err(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset));
        }
        self.verify_join_dataset(draft, session, visit, lease, dataset)
            .map_err(JoinApplyIssue::Dataset)
    }

    /// Explicit pure in-memory publication for these exact prepared choices.
    /// A form must never call this merely because a user opened the Picker.
    /// Host consent and effects policy remain separate from this API.
    pub fn publish_join_form(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &mut JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
        prepared: &PreparedJoinForm,
    ) -> Result<JoinDatasetResultLease, JoinApplyIssue> {
        self.require_prepared_join_form(draft, session, visit, lease, dataset, prepared)?;
        self.publish_synthetic_join_result(draft, session, visit, lease, prepared.request(dataset))
            .map_err(JoinApplyIssue::Dataset)
    }

    /// Native Stage obtains a real result receipt from the explicit pure
    /// publication, and never emits raw serialized key bindings itself.
    /// Apply uses the original existing JoinInsertionApply transaction.
    pub fn stage_join_form(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinFormStage<'_>,
    ) -> Result<StagedJoinInsertion, JoinApplyIssue> {
        self.require_prepared_join_form(
            draft,
            session,
            visit,
            lease,
            request.dataset,
            request.prepared,
        )?;
        self.stage_join_insertion(
            draft,
            session,
            visit,
            lease,
            JoinInsertionStage {
                slot: request.slot,
                node_id: request.node_id,
                fields: join_v1_fields()
                    .ok_or(JoinApplyIssue::Draft(DraftIssue::DirectedFields))?,
                action: request.prepared.request(request.dataset),
                publication: request.publication,
            },
        )
    }
}

impl NativeSortSchemaAttachment {
    /// Reuse the same typed preparation and real publication for saved forms.
    pub fn stage_saved_join_form(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: JoinSavedFormStage<'_>,
    ) -> Result<StagedSavedJoin, JoinApplyIssue> {
        self.require_prepared_join_form(
            draft,
            session,
            visit,
            lease,
            request.dataset,
            request.prepared,
        )?;
        self.stage_saved_join(
            draft,
            session,
            visit,
            lease,
            JoinSavedStage {
                target: request.target,
                action: request.prepared.request(request.dataset),
                publication: request.publication,
            },
        )
    }
}
