//! Operation-bound, inert Filter/Validate authoring on the installed native issuer.

use std::rc::{Rc, Weak};
use std::sync::{Arc, Weak as InstallationWeak};

use lensweft_catalog::Field;

use super::{AuthenticatedSchema, MetadataError, NativeSortSchemaAttachment, SortSchemaLease};
use crate::workflow::{
    column_identity::metadata_reference::MetadataReference,
    predicate::{
        filter_form::{prepare_filter_form, PreparedFilterForm},
        validate_form::{prepare_validate_form, PreparedValidateForm},
        PredicateColumnClause, PredicateFeedback, FILTER_ID, VALIDATE_ID,
    },
    v1, DraftEditError, WorkflowDraft, WorkflowError,
};
use crate::{Action, Bindings, CatalogAction, EditError, Id, InsertionSlot, UndoEntry, Variable};
mod grouping;
pub use grouping::{
    GroupingApplyIssue, GroupingConsumerVisit, GroupingFormStage, GroupingFormTargets,
    GroupingSavedStage, GroupingSchemaLease, GroupingStage, GroupingTargets,
    NativeGroupingOperation, StagedGrouping, StagedSavedGrouping,
};

mod typed;
pub use typed::{
    StagedTypedTable, StagedWire, TypedTableApplyIssue, TypedTableLease, TypedTableStage,
    TypedTableTarget, TypedTableVisit,
};

mod rows;
pub use rows::{RowColumn, RowLoopIssue, RowLoopStage, RowLoopTarget, StagedRowLoop};
mod saved;
pub use saved::{PredicateSavedStage, SavedTableTarget, StagedSavedPredicate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativePredicateOperation {
    Filter,
    Validate,
}

pub enum PredicateTargets<'a> {
    Filter {
        fields: [&'a Field; 3],
        destination: &'a Id,
    },
    Validate {
        fields: [&'a Field; 4],
        destinations: [&'a Id; 2],
    },
}

pub struct PredicateStage<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub targets: PredicateTargets<'a>,
    pub clauses: &'a [PredicateColumnClause<'a>],
}

#[derive(Debug, Eq, PartialEq)]
pub enum PredicateApplyIssue {
    Authority(MetadataError),
    Binding(PredicateFeedback),
    OperationMismatch,
    TargetChanged,
    Edit(DraftEditError),
}

impl From<MetadataError> for PredicateApplyIssue {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<EditError> for PredicateApplyIssue {
    fn from(error: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(error))
    }
}

/// The only strong owner of this form visit. A lease and a staged draft
/// cannot keep it alive after the view has been replaced or closed.
pub struct PredicateConsumerVisit {
    active: ActiveOperationVisit,
    operation: NativePredicateOperation,
}

struct ActiveOperationVisit {
    live: Rc<()>,
    installation: InstallationWeak<()>,
    source: Id,
}

/// Separate from any Sort grant. The underlying schema pin is private and
/// is never accepted by a public Sort method for this operation.
pub struct PredicateSchemaLease {
    visit: Weak<()>,
    identity: Rc<()>,
    pin: SortSchemaLease,
}

enum Prepared {
    Filter(PreparedFilterForm),
    Validate(PreparedValidateForm),
}

/// A sealed one-shot edit pinned to an operation, exact lease object, and
/// desired node/gap, but not the ownership of the publisher or form.
pub struct StagedPredicate {
    visit: Weak<()>,
    lease: Weak<()>,
    slot: InsertionSlot,
    node_id: Id,
    prepared: Prepared,
}

impl NativeSortSchemaAttachment {
    /// Opens an explicitly selected operation only on the trusted issuer
    /// already installed in this draft. No descriptive-metadata fallback.
    pub fn begin_predicate_visit(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        operation: NativePredicateOperation,
        source: &Id,
    ) -> Result<PredicateConsumerVisit, MetadataError> {
        let active = self.open_operation_visit(draft, session, source)?;
        Ok(PredicateConsumerVisit { active, operation })
    }

    fn open_operation_visit(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        source: &Id,
    ) -> Result<ActiveOperationVisit, MetadataError> {
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        self.authority
            .issuer
            .schema(draft.editor.document(), session, source)?;
        self.invalidate_sort_visits();
        let live = Rc::new(());
        self.predicate_visit = Rc::downgrade(&live);
        Ok(ActiveOperationVisit {
            live,
            installation: Arc::downgrade(&self.installation),
            source: source.clone(),
        })
    }

    fn require_operation_visit(&self, visit: &ActiveOperationVisit) -> Result<(), MetadataError> {
        if !visit
            .installation
            .ptr_eq(&Arc::downgrade(&self.installation))
            || !self.predicate_visit.ptr_eq(&Rc::downgrade(&visit.live))
        {
            return Err(MetadataError::ForeignSession);
        }
        Ok(())
    }

    pub fn predicate_lease(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &PredicateConsumerVisit,
    ) -> Result<PredicateSchemaLease, MetadataError> {
        self.operation_lease(draft, session, &visit.active)
    }

    fn operation_lease(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &ActiveOperationVisit,
    ) -> Result<PredicateSchemaLease, MetadataError> {
        self.require_operation_visit(visit)?;
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        let pin = self.authority.lease(
            draft.editor.document(),
            session,
            &self.authority.visit,
            &visit.source,
        )?;
        Ok(PredicateSchemaLease {
            visit: Rc::downgrade(&visit.live),
            identity: Rc::new(()),
            pin,
        })
    }

    /// The form uses a synchronous borrow to enumerate existing column
    /// choices. The borrow itself is neither a Stage receipt nor permission
    /// to use a different operation.
    pub fn predicate_schema<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a PredicateConsumerVisit,
        lease: &'a PredicateSchemaLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        self.operation_schema(draft, session, &visit.active, lease)
    }

    fn operation_schema<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a ActiveOperationVisit,
        lease: &'a PredicateSchemaLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        self.require_operation_visit(visit)?;
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        if !lease.visit.ptr_eq(&Rc::downgrade(&visit.live)) {
            return Err(MetadataError::ForeignSession);
        }
        self.authority.authenticated_schema(
            draft.editor.document(),
            session,
            &self.authority.visit,
            &visit.source,
            &lease.pin,
        )
    }

    /// Prepare performs no write. It verifies the gap, identifiers and
    /// canonical direction with a fresh proof reborrow on this exact visit.
    pub fn stage_predicate(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &PredicateConsumerVisit,
        lease: &PredicateSchemaLease,
        request: PredicateStage<'_>,
    ) -> Result<StagedPredicate, PredicateApplyIssue> {
        let proof = self.predicate_schema(draft, session, visit, lease)?;
        check_gap(draft, &request.slot, &request.node_id)?;
        let prepared = prepare_predicate(draft, visit, &proof, request.targets, request.clauses)?;
        Ok(StagedPredicate {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.identity),
            slot: request.slot,
            node_id: request.node_id,
            prepared,
        })
    }

    /// The native host supplies its current gap, not a replacement destination
    /// or node ID; both bindings and committed node remain the sealed Stage.
    pub fn apply_predicate(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &PredicateConsumerVisit,
        lease: &PredicateSchemaLease,
        expected_slot: &InsertionSlot,
        staged: StagedPredicate,
    ) -> Result<(), PredicateApplyIssue> {
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_slot != &staged.slot {
            return Err(PredicateApplyIssue::TargetChanged);
        }
        draft
            .editor
            .check_target(&staged.slot.workflow, staged.slot.revision)?;
        let (id, bindings) = {
            let proof = self.predicate_schema(draft, session, visit, lease)?;
            review_predicate(draft, visit, &proof, &staged.prepared)?
        };
        apply_tabular_stage(draft, staged.slot, staged.node_id, id, bindings)
            .map_err(PredicateApplyIssue::Edit)?;
        self.finish_tabular_edit(draft);
        Ok(())
    }

    pub fn revoke_predicate_visit(&mut self, visit: &PredicateConsumerVisit) -> bool {
        if self.require_operation_visit(&visit.active).is_err() {
            return false;
        }
        self.invalidate_sort_visits();
        true
    }
}

pub(super) fn check_gap(
    draft: &WorkflowDraft,
    slot: &InsertionSlot,
    node_id: &Id,
) -> Result<(), EditError> {
    let document = draft.editor.document();
    draft.editor.check_target(&slot.workflow, slot.revision)?;
    if crate::all_nodes(document.body()).any(|node| node.id() == node_id) {
        return Err(EditError::DuplicateNode(node_id.clone()));
    }
    let mut body = document.body();
    for step in &slot.scope {
        body = body
            .iter()
            .find(|node| node.id() == &step.parent)
            .and_then(|node| node.branch(step.branch))
            .ok_or(EditError::InvalidScope)?;
    }
    slot.index_in(body)?;
    Ok(())
}

pub(super) fn apply_tabular_stage(
    draft: &mut WorkflowDraft,
    slot: InsertionSlot,
    node_id: Id,
    id: &'static str,
    bindings: Bindings,
) -> Result<(), DraftEditError> {
    // The generic constructor and public commands cannot admit this
    // node. Foreground target/declaration and durable wire limits are
    // checked on a detached Editor candidate with exactly one history edit.
    let action = Action::Catalog(Box::new(CatalogAction {
        id,
        version: 1,
        bindings,
        text_parts: None,
        sort_columns: None,
    }));
    insert_table_action(draft, slot, node_id, action, &[])
}

pub(super) fn insert_table_action(
    draft: &mut WorkflowDraft,
    slot: InsertionSlot,
    node_id: Id,
    action: Action,
    tables: &[Variable],
) -> Result<(), DraftEditError> {
    let mut wire_too_large = false;
    let metadata = &draft.metadata;
    draft
        .editor
        .preflight_authoring_edit(
            |candidate| candidate.insert_with_tables(slot, node_id, action, tables),
            |candidate| {
                v1::encode(candidate, metadata)
                    .map(|_| ())
                    .map_err(|error| {
                        wire_too_large = matches!(error, WorkflowError::TooLarge);
                        EditError::InvalidBinding
                    })
            },
        )
        .map_err(|error| {
            if wire_too_large {
                DraftEditError::WireTooLarge
            } else {
                DraftEditError::Edit(error)
            }
        })
}

/// Whether an inserted step can declare these tables: it writes each of them,
/// and the workflow has no such place yet.
pub(super) fn check_new_tables(
    draft: &WorkflowDraft,
    target: &TypedTableTarget,
    destinations: &[&Id],
    declare: &[Variable],
) -> Result<(), EditError> {
    if declare.is_empty() {
        return Ok(());
    }
    let allowed = |table: &Variable| {
        destinations.contains(&&table.id)
            && matches!(target, TypedTableTarget::Insert { node_id, .. } if node_id != &table.id)
    };
    if !declare.iter().all(allowed) {
        return Err(EditError::InvalidBinding);
    }
    draft.editor.detached().declare_tables(declare)
}

/// Make the edit of a checked step. False when a saved step stays the same.
pub(super) fn put_table_step(
    draft: &mut WorkflowDraft,
    target: TypedTableTarget,
    incumbent: Option<Action>,
    action: Action,
    tables: &[Variable],
) -> Result<bool, DraftEditError> {
    match (target, incumbent) {
        (TypedTableTarget::Insert { slot, node_id }, None) => {
            insert_table_action(draft, slot, node_id, action, tables).map(|()| true)
        }
        (TypedTableTarget::Saved(target), Some(incumbent)) if tables.is_empty() => {
            replace_saved_action(
                draft,
                &target.workflow,
                target.revision,
                target.node_id,
                incumbent,
                action,
            )
        }
        _ => Err(DraftEditError::Edit(EditError::InvalidBinding)),
    }
}

/// The workflow with a checked step in it, as Save would write it. The draft
/// stays as it is.
pub(super) fn table_step_wire(
    draft: &WorkflowDraft,
    target: TypedTableTarget,
    incumbent: Option<Action>,
    action: Action,
    tables: &[Variable],
) -> Result<StagedWire, DraftEditError> {
    let mut copy = draft.detached();
    put_table_step(&mut copy, target, incumbent, action, tables)?;
    let bytes = v1::encode(&copy.editor, &copy.metadata).map_err(|error| match error {
        WorkflowError::TooLarge => DraftEditError::WireTooLarge,
        _ => DraftEditError::Edit(EditError::InvalidBinding),
    })?;
    Ok(StagedWire {
        bytes,
        revision: copy.editor.document().revision(),
    })
}

fn prepare_predicate(
    draft: &WorkflowDraft,
    visit: &PredicateConsumerVisit,
    proof: &AuthenticatedSchema<'_>,
    targets: PredicateTargets<'_>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<Prepared, PredicateApplyIssue> {
    let reference =
        MetadataReference::from_live(proof).map_err(|_| MetadataError::InvalidIdentity)?;
    let document = draft.editor.document();

    let prepared = match (visit.operation, targets) {
        (
            NativePredicateOperation::Filter,
            PredicateTargets::Filter {
                fields,
                destination,
            },
        ) => Prepared::Filter(
            prepare_filter_form(
                fields,
                document,
                &visit.active.source,
                destination,
                &reference,
                Some(proof),
                clauses,
            )
            .map_err(PredicateApplyIssue::Binding)?,
        ),
        (
            NativePredicateOperation::Validate,
            PredicateTargets::Validate {
                fields,
                destinations,
            },
        ) => Prepared::Validate(
            prepare_validate_form(
                fields,
                document,
                &visit.active.source,
                destinations,
                &reference,
                Some(proof),
                clauses,
            )
            .map_err(PredicateApplyIssue::Binding)?,
        ),
        _ => return Err(PredicateApplyIssue::OperationMismatch),
    };
    Ok(prepared)
}

fn review_predicate(
    draft: &WorkflowDraft,
    visit: &PredicateConsumerVisit,
    proof: &AuthenticatedSchema<'_>,
    prepared: &Prepared,
) -> Result<(&'static str, Bindings), PredicateApplyIssue> {
    Ok({
        let document = draft.editor.document();
        match (visit.operation, prepared) {
            (NativePredicateOperation::Filter, Prepared::Filter(form)) => (
                FILTER_ID,
                form.review(document, Some(proof))
                    .map_err(PredicateApplyIssue::Binding)?
                    .bindings()
                    .clone(),
            ),
            (NativePredicateOperation::Validate, Prepared::Validate(form)) => (
                VALIDATE_ID,
                form.review(document, Some(proof))
                    .map_err(PredicateApplyIssue::Binding)?
                    .bindings()
                    .clone(),
            ),
            _ => return Err(PredicateApplyIssue::OperationMismatch),
        }
    })
}

fn replace_saved_tabular(
    draft: &mut WorkflowDraft,
    workflow: &Id,
    expected_revision: u64,
    node_id: Id,
    incumbent: Action,
    id: &'static str,
    bindings: Bindings,
) -> Result<bool, DraftEditError> {
    // Existing detached Editor transaction and history entry, identical to
    // ordinary SetBinding's publication but with operation-bound admission.
    let action = Action::Catalog(Box::new(CatalogAction {
        id,
        version: 1,
        bindings,
        text_parts: None,
        sort_columns: None,
    }));
    replace_saved_action(
        draft,
        workflow,
        expected_revision,
        node_id,
        incumbent,
        action,
    )
}

pub(super) fn replace_saved_action(
    draft: &mut WorkflowDraft,
    workflow: &Id,
    expected_revision: u64,
    node_id: Id,
    incumbent: Action,
    action: Action,
) -> Result<bool, DraftEditError> {
    let changed = action != incumbent;
    let metadata = &draft.metadata;
    let mut wire_too_large = false;
    draft
        .editor
        .preflight_authoring_edit(
            |candidate| {
                candidate.check_target(workflow, expected_revision)?;
                action.validate_scope(&candidate.document.variables)?;
                let revision = candidate.next_revision();
                let current = crate::action_mut(&mut candidate.document.body, &node_id)?;
                if *current != incumbent {
                    return Err(EditError::InvalidBinding);
                }
                if !changed {
                    return Ok(());
                }
                let revision = revision?;
                let state = candidate.last_issued.next()?;
                let previous = std::mem::replace(current, action);
                candidate.record_edit(revision, state, UndoEntry::Binding { node_id, previous });
                Ok(())
            },
            |candidate| {
                v1::encode(candidate, metadata)
                    .map(|_| ())
                    .map_err(|error| {
                        wire_too_large = matches!(error, WorkflowError::TooLarge);
                        EditError::InvalidBinding
                    })
            },
        )
        .map_err(|error| {
            if wire_too_large {
                DraftEditError::WireTooLarge
            } else {
                DraftEditError::Edit(error)
            }
        })?;
    Ok(changed)
}
