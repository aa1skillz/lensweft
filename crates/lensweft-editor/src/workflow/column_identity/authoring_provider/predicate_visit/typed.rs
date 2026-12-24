//! Sort and Filter version 2 on the installed native issuer: insert a step, or
//! change a saved one of version 1 or 2, as one edit with one Undo.
use super::*;
use crate::workflow::typed_table::{TypedTableConfig, TypedTableError, TYPED_TABLE_VERSION};
use crate::{Input, Node};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypedTableTarget {
    Insert {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// A step of version 1 becomes version 2 with this edit.
    Saved(SavedTableTarget),
}

pub struct TypedTableStage {
    pub target: TypedTableTarget,
    pub destination: Id,
    pub config: TypedTableConfig,
}

#[derive(Debug, Eq, PartialEq)]
pub enum TypedTableApplyIssue {
    Authority(MetadataError),
    Config(TypedTableError),
    /// The step at this place is another one than the caller thinks.
    TargetChanged,
    Edit(DraftEditError),
}

impl TypedTableVisit {
    pub(super) fn source(&self) -> &Id {
        &self.active.source
    }

    pub(super) fn identity(&self) -> Weak<()> {
        Rc::downgrade(&self.active.live)
    }
}

impl TypedTableLease {
    pub(super) fn identity(&self) -> Weak<()> {
        Rc::downgrade(&self.0.identity)
    }
}

impl From<MetadataError> for TypedTableApplyIssue {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<TypedTableError> for TypedTableApplyIssue {
    fn from(error: TypedTableError) -> Self {
        Self::Config(error)
    }
}

impl From<EditError> for TypedTableApplyIssue {
    fn from(error: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(error))
    }
}

/// A live form for one typed Sort or Filter, not a grant for any other step.
pub struct TypedTableVisit {
    active: ActiveOperationVisit,
}

pub struct TypedTableLease(PredicateSchemaLease);

/// A checked edit that is used once and keeps no form alive.
pub struct StagedTypedTable {
    visit: Weak<()>,
    lease: Weak<()>,
    target: TypedTableTarget,
    /// The step that a saved target had when this was staged.
    incumbent: Option<Action>,
    destination: Id,
    config: TypedTableConfig,
}

/// The step an edit would replace; none for an insertion that still fits.
fn incumbent(
    draft: &WorkflowDraft,
    target: &TypedTableTarget,
    source: &Id,
    id: &str,
) -> Result<Option<Action>, TypedTableApplyIssue> {
    use TypedTableApplyIssue::TargetChanged;

    let target = match target {
        TypedTableTarget::Insert { slot, node_id } => {
            check_gap(draft, slot, node_id)?;
            return Ok(None);
        }
        TypedTableTarget::Saved(target) => target,
    };
    draft
        .editor
        .check_target(&target.workflow, target.revision)?;
    let node =
        crate::all_nodes(draft.editor.document().body()).find(|node| node.id() == &target.node_id);
    let Some(Node::Action {
        action: action @ Action::Catalog(catalog),
        ..
    }) = node
    else {
        return Err(TargetChanged);
    };
    let same_source =
        matches!(catalog.bindings.inputs.get("table"), Some(Input::Variable(id)) if id == source);
    let replaceable = catalog.id == id && matches!(catalog.version, 1 | TYPED_TABLE_VERSION);
    if !same_source || !replaceable {
        return Err(TargetChanged);
    }
    Ok(Some(action.clone()))
}

impl NativeSortSchemaAttachment {
    pub fn begin_typed_table_visit(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        source: &Id,
    ) -> Result<TypedTableVisit, MetadataError> {
        let active = self.open_operation_visit(draft, session, source)?;
        Ok(TypedTableVisit { active })
    }

    pub fn typed_table_lease(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
    ) -> Result<TypedTableLease, MetadataError> {
        self.operation_lease(draft, session, &visit.active)
            .map(TypedTableLease)
    }

    /// The live columns a form can offer. This allows no edit by itself.
    pub fn typed_table_schema<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a TypedTableVisit,
        lease: &'a TypedTableLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        self.operation_schema(draft, session, &visit.active, &lease.0)
    }

    /// Check the whole edit without changing the workflow.
    pub fn stage_typed_table(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        request: TypedTableStage,
    ) -> Result<StagedTypedTable, TypedTableApplyIssue> {
        let proof = self.typed_table_schema(draft, session, visit, lease)?;
        let source = &visit.active.source;
        let config = request.config;
        let incumbent = incumbent(draft, &request.target, source, config.action_id())?;
        let document = draft.editor.document();
        config.action(document, source, &request.destination, &proof)?;
        Ok(StagedTypedTable {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.0.identity),
            target: request.target,
            incumbent,
            destination: request.destination,
            config,
        })
    }

    /// Check everything again on the present workflow and columns, then make
    /// one edit. A refused edit changes nothing.
    pub fn apply_typed_table(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        expected_target: &TypedTableTarget,
        staged: StagedTypedTable,
    ) -> Result<(), TypedTableApplyIssue> {
        use TypedTableApplyIssue as E;

        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.0.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        let source = &visit.active.source;
        if expected_target != &staged.target
            || incumbent(draft, &staged.target, source, staged.config.action_id())?
                != staged.incumbent
        {
            return Err(E::TargetChanged);
        }
        let action = {
            let proof = self.typed_table_schema(draft, session, visit, lease)?;
            let document = draft.editor.document();
            let destination = &staged.destination;
            staged
                .config
                .action(document, source, destination, &proof)?
        };
        let changed = match (staged.target, staged.incumbent) {
            (TypedTableTarget::Insert { slot, node_id }, _) => {
                insert_table_action(draft, slot, node_id, action).map(|()| true)
            }
            (TypedTableTarget::Saved(target), Some(incumbent)) => replace_saved_action(
                draft,
                &target.workflow,
                target.revision,
                target.node_id,
                incumbent,
                action,
            ),
            (TypedTableTarget::Saved(_), None) => return Err(E::TargetChanged),
        }
        .map_err(E::Edit)?;
        if changed {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }

    pub fn revoke_typed_table_visit(&mut self, visit: &TypedTableVisit) -> bool {
        if self.require_operation_visit(&visit.active).is_err() {
            return false;
        }
        self.invalidate_sort_visits();
        true
    }
}
