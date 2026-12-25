//! Sort and Filter version 2 on the installed native issuer: insert a step, or
//! change a saved one of version 1 or 2, as one edit with one Undo.
use super::*;
use crate::workflow::typed_table::{TypedTableConfig, TypedTableError, TYPED_TABLE_VERSION};
use crate::{Input, Node, Scope, Variable};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypedTableTarget {
    Insert {
        slot: InsertionSlot,
        node_id: Id,
    },
    /// A step of version 1 becomes version 2 with this edit.
    Saved(SavedTableTarget),
}

/// The bytes of a workflow with a staged step in it, to look at the result
/// before the edit is made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedWire {
    pub bytes: Vec<u8>,
    /// The revision that `bytes` has: the next one of the draft, or the present
    /// one if a saved step stays the same.
    pub revision: u64,
}

pub struct TypedTableStage {
    pub target: TypedTableTarget,
    pub destination: Id,
    /// New Local tables of an inserted step: each must be a destination. One
    /// Undo takes the step and these tables back together.
    pub declare: Vec<Variable>,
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
    declare: Vec<Variable>,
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
    // Another table takes its place only if the step can read that one.
    let document = draft.editor.document();
    let readable = same_source
        || document
            .variables()
            .iter()
            .any(|one| one.id == *source && one.scope == Scope::Input)
        || draft
            .editor
            .tables_before(&target.node_id)?
            .contains(&source);
    let replaceable = catalog.id == id && matches!(catalog.version, 1 | TYPED_TABLE_VERSION);
    if !readable || !replaceable {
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
        // A form that is no longer live says so first.
        self.typed_table_schema(draft, session, visit, lease)?;
        let (source, id) = (&visit.active.source, request.config.action_id());
        let incumbent = incumbent(draft, &request.target, source, id)?;
        let staged = StagedTypedTable {
            visit: Rc::downgrade(&visit.active.live),
            lease: Rc::downgrade(&lease.0.identity),
            target: request.target,
            incumbent,
            destination: request.destination,
            declare: request.declare,
            config: request.config,
        };
        self.typed_table_action(draft, session, visit, lease, &staged)?;
        Ok(staged)
    }

    /// Check everything again on the present workflow and columns.
    fn typed_table_action(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        staged: &StagedTypedTable,
    ) -> Result<Action, TypedTableApplyIssue> {
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.active.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.0.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        let (source, config) = (&visit.active.source, &staged.config);
        if incumbent(draft, &staged.target, source, config.action_id())? != staged.incumbent {
            return Err(TypedTableApplyIssue::TargetChanged);
        }
        let proof = self.typed_table_schema(draft, session, visit, lease)?;
        let (destination, declare) = (&staged.destination, &staged.declare);
        check_new_tables(draft, &staged.target, &[destination], declare)?;
        let document = draft.editor.document();
        Ok(config.action(document, source, destination, declare, &proof)?)
    }

    /// The workflow with the staged step in it, for a preview. This changes
    /// nothing and the staged edit can still be made.
    pub fn typed_table_wire(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        staged: &StagedTypedTable,
    ) -> Result<StagedWire, TypedTableApplyIssue> {
        let action = self.typed_table_action(draft, session, visit, lease, staged)?;
        let (target, incumbent) = (staged.target.clone(), staged.incumbent.clone());
        table_step_wire(draft, target, incumbent, action, &staged.declare)
            .map_err(TypedTableApplyIssue::Edit)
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
        let action = self.typed_table_action(draft, session, visit, lease, &staged)?;
        if expected_target != &staged.target {
            return Err(TypedTableApplyIssue::TargetChanged);
        }
        let (target, incumbent) = (staged.target, staged.incumbent);
        if put_table_step(draft, target, incumbent, action, &staged.declare)
            .map_err(TypedTableApplyIssue::Edit)?
        {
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
