//! Join version 2 on the installed native issuer: insert a step, or change a
//! saved one of version 1 or 2, as one edit with one Undo.
use std::rc::{Rc, Weak};

use super::{JoinConsumerVisit, JoinSourceLease, NativeSortSchemaAttachment};
use crate::{
    workflow::{
        column_identity::authoring_provider::{
            predicate_visit::{check_gap, check_new_tables, put_table_step, table_step_wire},
            MetadataError, StagedWire, TypedTableTarget,
        },
        group_join::join::ID,
        typed_join::{
            CompareTables, TypedJoin, TypedJoinError, COMPARE_VERSION, TYPED_JOIN_VERSION,
        },
        CompareEdit, DraftEditError, RecordedEdit, WorkflowDraft,
    },
    Action, EditError, Id, Input, Node, Variable,
};

pub struct CompareStage {
    pub target: TypedTableTarget,
    pub destination: Id,
    pub declare: Vec<Variable>,
    pub compare: CompareTables,
}

pub struct TypedJoinStage {
    /// A saved step must have the two tables of the visit, in the same order.
    pub target: TypedTableTarget,
    /// The result, then the rows of the left table without a partner.
    pub destinations: [Id; 2],
    /// New Local tables of an inserted step: each must be a destination. One
    /// Undo takes the step and these tables back together.
    pub declare: Vec<Variable>,
    pub join: TypedJoin,
}

#[derive(Debug, Eq, PartialEq)]
pub enum TypedJoinApplyIssue {
    Authority(MetadataError),
    Config(TypedJoinError),
    /// The step at this place is another one than the caller thinks.
    TargetChanged,
    Edit(DraftEditError),
}

impl From<MetadataError> for TypedJoinApplyIssue {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<TypedJoinError> for TypedJoinApplyIssue {
    fn from(error: TypedJoinError) -> Self {
        Self::Config(error)
    }
}

impl From<EditError> for TypedJoinApplyIssue {
    fn from(error: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(error))
    }
}

/// A checked edit that is used once and keeps no form alive.
pub struct StagedCompare(StagedTypedJoin);

enum Operation {
    Join(TypedJoin, [Id; 2]),
    Compare(CompareTables, Id),
}

pub struct StagedTypedJoin {
    visit: Weak<()>,
    lease: Weak<()>,
    target: TypedTableTarget,
    /// The step that a saved target had when this was staged.
    incumbent: Option<Action>,
    declare: Vec<Variable>,
    operation: Operation,
}

/// The step an edit would replace; none for an insertion that still fits.
fn incumbent(
    draft: &WorkflowDraft,
    target: &TypedTableTarget,
    sources: &[Id; 2],
    compare: bool,
) -> Result<Option<Action>, TypedJoinApplyIssue> {
    use TypedJoinApplyIssue::TargetChanged;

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
    let same_sources = ["left", "right"].iter().zip(sources).all(|(field, source)| {
        matches!(catalog.bindings.inputs.get(*field), Some(Input::Variable(id)) if id == source)
    });
    let replaceable = catalog.id == ID
        && if compare {
            catalog.version == COMPARE_VERSION
        } else {
            matches!(catalog.version, 1 | TYPED_JOIN_VERSION)
        };
    // Compare can repair either binding. The new pair is authenticated by
    // the live visit and lease, and the incumbent is pinned through Apply.
    if (!compare && !same_sources) || !replaceable {
        return Err(TargetChanged);
    }
    Ok(Some(action.clone()))
}

impl NativeSortSchemaAttachment {
    /// Check the whole edit without changing the workflow.
    pub fn stage_typed_join(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: TypedJoinStage,
    ) -> Result<StagedTypedJoin, TypedJoinApplyIssue> {
        let incumbent = incumbent(draft, &request.target, &visit.sources, false)?;
        let staged = StagedTypedJoin {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            target: request.target,
            incumbent,

            declare: request.declare,
            operation: Operation::Join(request.join, request.destinations),
        };
        self.typed_join_action(draft, session, visit, lease, &staged)?;
        Ok(staged)
    }

    /// Check everything again on the present workflow and columns.
    fn typed_join_action(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        staged: &StagedTypedJoin,
    ) -> Result<Action, TypedJoinApplyIssue> {
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if incumbent(
            draft,
            &staged.target,
            &visit.sources,
            matches!(staged.operation, Operation::Compare(..)),
        )? != staged.incumbent
        {
            return Err(TypedJoinApplyIssue::TargetChanged);
        }
        let [left, right] = self.join_schemas(draft, session, visit, lease)?;
        let document = draft.editor.document();
        let sources = visit.sources.each_ref();
        let schemas = [&left, &right];
        let declare = &staged.declare;
        Ok(match &staged.operation {
            Operation::Join(join, destinations) => {
                let destinations = destinations.each_ref();
                check_new_tables(draft, &staged.target, &destinations, declare)?;
                join.action(document, sources, destinations, declare, schemas)?
            }
            Operation::Compare(compare, table) => {
                check_new_tables(draft, &staged.target, &[table], declare)?;
                compare.action(document, sources, table, declare, schemas)?
            }
        })
    }

    pub fn stage_compare(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: CompareStage,
    ) -> Result<StagedCompare, TypedJoinApplyIssue> {
        let incumbent = incumbent(draft, &request.target, &visit.sources, true)?;
        let staged = StagedTypedJoin {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            target: request.target,
            incumbent,
            declare: request.declare,
            operation: Operation::Compare(request.compare, request.destination),
        };
        self.typed_join_action(draft, session, visit, lease, &staged)?;
        Ok(StagedCompare(staged))
    }

    pub fn compare_wire(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        staged: &StagedCompare,
    ) -> Result<StagedWire, TypedJoinApplyIssue> {
        self.typed_join_wire(draft, session, visit, lease, &staged.0)
    }

    pub fn apply_compare(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        expected_target: &TypedTableTarget,
        staged: StagedCompare,
    ) -> Result<(), TypedJoinApplyIssue> {
        self.apply_typed_join(draft, session, visit, lease, expected_target, staged.0)
    }

    /// The workflow with the staged step in it, for a preview. This changes
    /// nothing and the staged edit can still be made.
    pub fn typed_join_wire(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        staged: &StagedTypedJoin,
    ) -> Result<StagedWire, TypedJoinApplyIssue> {
        let action = self.typed_join_action(draft, session, visit, lease, staged)?;
        let (target, incumbent) = (staged.target.clone(), staged.incumbent.clone());
        table_step_wire(draft, target, incumbent, action, &staged.declare)
            .map_err(TypedJoinApplyIssue::Edit)
    }

    /// Check everything again on the present workflow and columns, then make
    /// one edit. A refused edit changes nothing.
    pub fn apply_typed_join(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        expected_target: &TypedTableTarget,
        staged: StagedTypedJoin,
    ) -> Result<(), TypedJoinApplyIssue> {
        let action = self.typed_join_action(draft, session, visit, lease, &staged)?;
        if expected_target != &staged.target {
            return Err(TypedJoinApplyIssue::TargetChanged);
        }
        let (target, incumbent) = (staged.target, staged.incumbent);
        let changed = match staged.operation {
            Operation::Compare(..) => CompareEdit {
                target,
                incumbent,
                action,
                declare: staged.declare,
            }
            .apply(draft),
            Operation::Join(..) => {
                put_table_step(draft, target, incumbent, action, &staged.declare)
            }
        }
        .map_err(TypedJoinApplyIssue::Edit)?;
        if changed {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }
}

impl CompareEdit {
    fn apply(self, draft: &mut WorkflowDraft) -> Result<bool, DraftEditError> {
        let changed = put_table_step(
            draft,
            self.target.clone(),
            self.incumbent.clone(),
            self.action.clone(),
            &self.declare,
        )?;
        if changed {
            draft.history.redo_edits.clear();
            draft.history.redo_base = None;
            draft.history.applied_edits.push((
                draft.editor.history_state(),
                RecordedEdit::Compare(Box::new(self)),
            ));
        }
        Ok(changed)
    }

    pub(in crate::workflow) fn replay(
        mut self,
        draft: &mut WorkflowDraft,
    ) -> Result<(), DraftEditError> {
        let revision = draft.editor.document().revision();
        match &mut self.target {
            TypedTableTarget::Insert { slot, .. } => slot.revision = revision,
            TypedTableTarget::Saved(target) => target.revision = revision,
        }
        self.apply(draft).map(|_| ())
    }
}
