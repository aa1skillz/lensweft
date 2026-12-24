//! Join version 2 on the installed native issuer: insert a step, or change a
//! saved one of version 1 or 2, as one edit with one Undo.
use std::rc::{Rc, Weak};

use super::{JoinConsumerVisit, JoinSourceLease, NativeSortSchemaAttachment};
use crate::{
    workflow::{
        column_identity::authoring_provider::{
            predicate_visit::{check_gap, insert_table_action, replace_saved_action},
            MetadataError, TypedTableTarget,
        },
        group_join::join::ID,
        typed_join::{TypedJoin, TypedJoinError, TYPED_JOIN_VERSION},
        DraftEditError, WorkflowDraft,
    },
    Action, EditError, Id, Input, Node,
};

pub struct TypedJoinStage {
    /// A saved step must have the two tables of the visit, in the same order.
    pub target: TypedTableTarget,
    /// The result, then the rows of the left table without a partner.
    pub destinations: [Id; 2],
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
pub struct StagedTypedJoin {
    visit: Weak<()>,
    lease: Weak<()>,
    target: TypedTableTarget,
    /// The step that a saved target had when this was staged.
    incumbent: Option<Action>,
    destinations: [Id; 2],
    join: TypedJoin,
}

/// The step an edit would replace; none for an insertion that still fits.
fn incumbent(
    draft: &WorkflowDraft,
    target: &TypedTableTarget,
    sources: &[Id; 2],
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
    let replaceable = catalog.id == ID && matches!(catalog.version, 1 | TYPED_JOIN_VERSION);
    if !same_sources || !replaceable {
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
        let incumbent = incumbent(draft, &request.target, &visit.sources)?;
        let staged = StagedTypedJoin {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            target: request.target,
            incumbent,
            destinations: request.destinations,
            join: request.join,
        };
        self.typed_join_action(draft, session, visit, lease, &staged)?;
        Ok(staged)
    }

    fn typed_join_action(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        staged: &StagedTypedJoin,
    ) -> Result<Action, TypedJoinApplyIssue> {
        let [left, right] = self.join_schemas(draft, session, visit, lease)?;
        Ok(staged.join.action(
            draft.editor.document(),
            visit.sources.each_ref(),
            staged.destinations.each_ref(),
            [&left, &right],
        )?)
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
        use TypedJoinApplyIssue as E;

        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_target != &staged.target
            || incumbent(draft, &staged.target, &visit.sources)? != staged.incumbent
        {
            return Err(E::TargetChanged);
        }
        let action = self.typed_join_action(draft, session, visit, lease, &staged)?;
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
}
