//! Inert Group and Deduplicate on the existing installed native issuer only.
use std::rc::{Rc, Weak};

use lensweft_catalog::Field;
use serde_json::Value;

use super::{
    apply_tabular_stage, check_gap, ActiveOperationVisit, AuthenticatedSchema, MetadataError,
    NativeSortSchemaAttachment, PredicateSchemaLease, WorkflowDraft,
};
use crate::workflow::{
    column_identity::ColumnRef,
    deduplicate_binding::{
        build_deduplicate_literals, deduplicate_v1_fields, parse_deduplicate_literals,
        stage_deduplicate_authoring, DeduplicateBindingIssue, DeduplicateLiterals,
        DeduplicateTables, ID as DEDUPLICATE_ID,
    },
    group_join::{
        group::{
            build_group_literals_from_refs, group_v1_fields, stage_group_authoring,
            GroupDraftLiterals, ID as GROUP_ID,
        },
        DraftIssue,
    },
    DraftEditError, JsonLiteral,
};
mod saved;
use crate::{Bindings, EditError, Id, Input, InsertionSlot, WorkflowDocument};
pub use saved::{GroupingSavedStage, StagedSavedGrouping};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeGroupingOperation {
    Group,
    Deduplicate,
}

pub enum GroupingTargets<'a> {
    Group {
        fields: [&'a Field; 4],
        destination: &'a Id,
        keys: &'a str,
        aggregations: &'a str,
    },
    Deduplicate {
        fields: [&'a Field; 5],
        retained: &'a Id,
        duplicates: &'a Id,
        keys: &'a str,
        policy: &'a str,
    },
}

pub struct GroupingStage<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub targets: GroupingTargets<'a>,
}

/// Selections from a typed form; captions and visual indices are not identity.
pub enum GroupingFormTargets<'a> {
    Group {
        fields: [&'a Field; 4],
        destination: &'a Id,
        ordered_keys: &'a [ColumnRef],
        count_alias: &'a str,
    },
    Deduplicate {
        fields: [&'a Field; 5],
        retained: &'a Id,
        duplicates: &'a Id,
        ordered_keys: &'a [ColumnRef],
        retain_policy: &'a str,
    },
}

pub struct GroupingFormStage<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub targets: GroupingFormTargets<'a>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum GroupingApplyIssue {
    Authority(MetadataError),
    Group(DraftIssue),
    Deduplicate(DeduplicateBindingIssue),
    OperationMismatch,
    TargetChanged,
    Edit(DraftEditError),
}

impl From<MetadataError> for GroupingApplyIssue {
    fn from(e: MetadataError) -> Self {
        Self::Authority(e)
    }
}

impl From<EditError> for GroupingApplyIssue {
    fn from(e: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(e))
    }
}

/// A live Group/Deduplicate form, not a Predicate or Sort grant.
pub struct GroupingConsumerVisit {
    active: ActiveOperationVisit,
    operation: NativeGroupingOperation,
}

pub struct GroupingSchemaLease(PredicateSchemaLease);

/// One-shot authored intent; cannot keep its operation or lease alive.
pub struct StagedGrouping {
    visit: Weak<()>,
    lease: Weak<()>,
    slot: InsertionSlot,
    node_id: Id,
    config: PreparedGrouping,
}

impl StagedGrouping {
    fn seal(
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        slot: InsertionSlot,
        node_id: Id,
        config: PreparedGrouping,
    ) -> Self {
        Self {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.0.identity),
            slot,
            node_id,
            config,
        }
    }
}

enum PreparedGrouping {
    Group {
        destination: Id,
        keys: String,
        aggregations: String,
    },
    Deduplicate {
        retained: Id,
        duplicates: Id,
        keys: String,
        policy: String,
    },
}

impl NativeSortSchemaAttachment {
    pub fn begin_grouping_visit(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        operation: NativeGroupingOperation,
        source: &Id,
    ) -> Result<GroupingConsumerVisit, MetadataError> {
        let active = self.open_operation_visit(draft, session, source)?;
        Ok(GroupingConsumerVisit { active, operation })
    }

    pub fn grouping_lease(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
    ) -> Result<GroupingSchemaLease, MetadataError> {
        self.operation_lease(draft, session, &visit.active)
            .map(GroupingSchemaLease)
    }

    /// Synchronously borrow the exact live grouping visit to enumerate the
    /// existing visible non-null Text choices. Does not authorize an edit.
    pub fn grouping_schema<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a GroupingConsumerVisit,
        lease: &'a GroupingSchemaLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        self.operation_schema(draft, session, &visit.active, &lease.0)
    }

    pub fn stage_grouping(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        request: GroupingStage<'_>,
    ) -> Result<StagedGrouping, GroupingApplyIssue> {
        use GroupingApplyIssue as E;

        let proof = self.grouping_schema(draft, session, visit, lease)?;
        let source = &visit.active.source;
        let document = draft.editor.document();
        check_gap(draft, &request.slot, &request.node_id)?;
        let config = match (visit.operation, request.targets) {
            (
                NativeGroupingOperation::Group,
                GroupingTargets::Group {
                    fields,
                    destination,
                    keys,
                    aggregations,
                },
            ) => {
                let canonical = stage_group_authoring(
                    document,
                    fields,
                    source,
                    destination,
                    &proof,
                    keys,
                    aggregations,
                )
                .and_then(|current| current.literals())
                .map_err(E::Group)?;
                PreparedGrouping::from_group(destination, canonical)
            }
            (
                NativeGroupingOperation::Deduplicate,
                GroupingTargets::Deduplicate {
                    fields,
                    retained,
                    duplicates,
                    keys,
                    policy,
                },
            ) => {
                let canonical = parse_deduplicate_literals(keys, policy).map_err(E::Deduplicate)?;
                stage_deduplicate_authoring(
                    fields,
                    document,
                    DeduplicateTables {
                        source,
                        retained,
                        duplicates,
                    },
                    &canonical,
                    Some(&proof),
                )
                .map_err(E::Deduplicate)?;
                PreparedGrouping::from_deduplicate(retained, duplicates, canonical)
            }
            _ => return Err(E::OperationMismatch),
        };
        Ok(StagedGrouping::seal(
            visit,
            lease,
            request.slot,
            request.node_id,
            config,
        ))
    }

    /// Stage explicit typed choices with fresh proof. This produces the same
    /// sealed edit as the raw entry, without requiring wire construction in
    /// the host. Apply must still reborrow from this exact lease.
    pub fn stage_grouping_form(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        request: GroupingFormStage<'_>,
    ) -> Result<StagedGrouping, GroupingApplyIssue> {
        let proof = self.grouping_schema(draft, session, visit, lease)?;
        let source = &visit.active.source;
        let document = draft.editor.document();
        check_gap(draft, &request.slot, &request.node_id)?;
        let config =
            prepare_grouping_form(visit.operation, request.targets, document, source, &proof)?;
        Ok(StagedGrouping::seal(
            visit,
            lease,
            request.slot,
            request.node_id,
            config,
        ))
    }

    /// Apply is inert authoring only. The live host supplies its current gap,
    /// never replacement bindings or a different node ID.
    pub fn apply_grouping(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &GroupingConsumerVisit,
        lease: &GroupingSchemaLease,
        expected_slot: &InsertionSlot,
        staged: StagedGrouping,
    ) -> Result<(), GroupingApplyIssue> {
        use GroupingApplyIssue as E;
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.0.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_slot != &staged.slot {
            return Err(E::TargetChanged);
        }
        draft
            .editor
            .check_target(&staged.slot.workflow, staged.slot.revision)?;
        let (id, bindings) = {
            let proof = self.grouping_schema(draft, session, visit, lease)?;
            staged.config.review(
                visit.operation,
                draft.editor.document(),
                &visit.active.source,
                &proof,
            )?
        };
        apply_tabular_stage(draft, staged.slot, staged.node_id, id, bindings).map_err(E::Edit)?;
        self.finish_tabular_edit(draft);
        Ok(())
    }

    pub fn revoke_grouping_visit(&mut self, visit: &GroupingConsumerVisit) -> bool {
        if self.require_operation_visit(&visit.active).is_err() {
            return false;
        }
        self.invalidate_sort_visits();
        true
    }
}

impl PreparedGrouping {
    fn from_group(destination: &Id, canonical: GroupDraftLiterals) -> Self {
        Self::Group {
            destination: destination.clone(),
            keys: canonical.keys().to_owned(),
            aggregations: canonical.aggregations().to_owned(),
        }
    }

    fn from_deduplicate(retained: &Id, duplicates: &Id, canonical: DeduplicateLiterals) -> Self {
        Self::Deduplicate {
            retained: retained.clone(),
            duplicates: duplicates.clone(),
            keys: canonical.keys().to_string(),
            policy: canonical.policy().to_string(),
        }
    }

    fn review(
        &self,
        operation: NativeGroupingOperation,
        document: &WorkflowDocument,
        source: &Id,
        proof: &AuthenticatedSchema<'_>,
    ) -> Result<(&'static str, Bindings), GroupingApplyIssue> {
        use GroupingApplyIssue as E;
        match (operation, self) {
            (
                NativeGroupingOperation::Group,
                Self::Group {
                    destination,
                    keys,
                    aggregations,
                },
            ) => {
                let fields = group_v1_fields().ok_or(E::Group(DraftIssue::DirectedFields))?;
                let [table, key_field, aggregates, output] = fields;
                let canonical = stage_group_authoring(
                    document,
                    fields,
                    source,
                    destination,
                    proof,
                    keys,
                    aggregations,
                )
                .and_then(|current| current.literals())
                .map_err(E::Group)?;
                Ok((
                    GROUP_ID,
                    Bindings {
                        inputs: [
                            (table.key.into(), Input::Variable(source.clone())),
                            (
                                key_field.key.into(),
                                Input::Json(checked_payload(canonical.keys(), "List")?),
                            ),
                            (
                                aggregates.key.into(),
                                Input::Json(checked_payload(canonical.aggregations(), "JSON")?),
                            ),
                        ]
                        .into(),
                        outputs: [(output.key.into(), destination.clone())].into(),
                    },
                ))
            }
            (
                NativeGroupingOperation::Deduplicate,
                Self::Deduplicate {
                    retained,
                    duplicates,
                    keys,
                    policy,
                },
            ) => {
                let fields = deduplicate_v1_fields()
                    .ok_or(E::Deduplicate(DeduplicateBindingIssue::Descriptor))?;
                let [table, key_field, policy_field, retained_field, duplicates_field] = fields;
                let canonical = parse_deduplicate_literals(keys, policy).map_err(E::Deduplicate)?;
                stage_deduplicate_authoring(
                    fields,
                    document,
                    DeduplicateTables {
                        source,
                        retained,
                        duplicates,
                    },
                    &canonical,
                    Some(proof),
                )
                .map_err(E::Deduplicate)?;
                let key_payload = payload(canonical.keys(), "List")?;
                let policy = payload(canonical.policy(), "Text")?
                    .as_str()
                    .ok_or(EditError::InvalidBinding)?;
                Ok((
                    DEDUPLICATE_ID,
                    Bindings {
                        inputs: [
                            (table.key.into(), Input::Variable(source.clone())),
                            (
                                key_field.key.into(),
                                Input::Json(
                                    JsonLiteral::from_projected(key_payload.clone())
                                        .map_err(|_| EditError::InvalidBinding)?,
                                ),
                            ),
                            (policy_field.key.into(), Input::Text(policy.to_owned())),
                        ]
                        .into(),
                        outputs: [
                            (retained_field.key.into(), retained.clone()),
                            (duplicates_field.key.into(), duplicates.clone()),
                        ]
                        .into(),
                    },
                ))
            }
            _ => Err(E::OperationMismatch),
        }
    }
}

// The signed action-specific builders already checked the full grammar.
// Project only their validated payload, not an arbitrary new wire envelope.
fn payload<'a>(binding: &'a Value, ty: &str) -> Result<&'a Value, EditError> {
    let value = binding.get("value").ok_or(EditError::InvalidBinding)?;
    if binding["kind"].as_str() != Some("literal") || value["type"].as_str() != Some(ty) {
        return Err(EditError::InvalidBinding);
    }
    value.get("value").ok_or(EditError::InvalidBinding)
}

fn checked_payload(raw: &str, ty: &str) -> Result<JsonLiteral, EditError> {
    let canonical = JsonLiteral::parse(raw).map_err(|_| EditError::InvalidBinding)?;
    JsonLiteral::from_projected(payload(canonical.as_value(), ty)?.clone())
        .map_err(|_| EditError::InvalidBinding)
}

fn prepare_grouping_form(
    operation: NativeGroupingOperation,
    targets: GroupingFormTargets<'_>,
    document: &WorkflowDocument,
    source: &Id,
    proof: &AuthenticatedSchema<'_>,
) -> Result<PreparedGrouping, GroupingApplyIssue> {
    use GroupingApplyIssue as E;
    let config = match (operation, targets) {
        (
            NativeGroupingOperation::Group,
            GroupingFormTargets::Group {
                fields,
                destination,
                ordered_keys,
                count_alias,
            },
        ) => PreparedGrouping::from_group(
            destination,
            build_group_literals_from_refs(
                document,
                fields,
                source,
                destination,
                proof,
                ordered_keys.iter(),
                count_alias,
            )
            .map_err(E::Group)?,
        ),
        (
            NativeGroupingOperation::Deduplicate,
            GroupingFormTargets::Deduplicate {
                fields,
                retained,
                duplicates,
                ordered_keys,
                retain_policy,
            },
        ) => PreparedGrouping::from_deduplicate(
            retained,
            duplicates,
            build_deduplicate_literals(
                fields,
                document,
                DeduplicateTables {
                    source,
                    retained,
                    duplicates,
                },
                ordered_keys,
                retain_policy,
                proof,
            )
            .map_err(E::Deduplicate)?,
        ),
        _ => return Err(E::OperationMismatch),
    };
    Ok(config)
}
