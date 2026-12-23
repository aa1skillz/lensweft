//! Saved Sort reconfiguration over the installed live issuer only.
use super::super::predicate_visit::replace_saved_action;

use super::*;
use crate::workflow::{
    column_identity::SortKey,
    sort_binding::{
        build_sort_literal, sort_authoring_fields, stage_sort_authoring, SortBindingIssue, SORT_ID,
    },
    DraftEditError,
};
use crate::{Action, Input, Node};

use super::super::SavedTableTarget;
#[derive(Debug, Eq, PartialEq)]
pub enum SortControlIssue {
    TargetChanged,
    Insert(SortInsertIssue),
}

impl From<SortInsertIssue> for SortControlIssue {
    fn from(value: SortInsertIssue) -> Self {
        Self::Insert(value)
    }
}
impl From<MetadataError> for SortControlIssue {
    fn from(value: MetadataError) -> Self {
        Self::Insert(SortInsertIssue::Authority(value))
    }
}
impl From<SortBindingIssue> for SortControlIssue {
    fn from(value: SortBindingIssue) -> Self {
        Self::Insert(SortInsertIssue::Binding(value))
    }
}

pub struct SortSavedStage<'a> {
    pub target: SavedTableTarget,
    pub destination: &'a Id,
    pub ordered_keys: &'a [SortKey],
}

pub struct StagedSavedSort {
    visit: Weak<()>,
    lease: Weak<()>,
    target: SavedTableTarget,
    incumbent: Action,
    destination: Id,
    literal: String,
}

fn current_saved<'a>(
    draft: &'a WorkflowDraft,
    target: &SavedTableTarget,
    source: &Id,
) -> Result<&'a Action, SortControlIssue> {
    draft
        .editor
        .check_target(&target.workflow, target.revision)
        .map_err(|error| SortInsertIssue::Edit(DraftEditError::Edit(error)))?;
    let node = crate::all_nodes(draft.editor().document().body())
        .find(|node| node.id() == &target.node_id)
        .ok_or(SortControlIssue::TargetChanged)?;
    let Node::Action {
        action: action @ Action::Catalog(catalog),
        ..
    } = node
    else {
        return Err(SortControlIssue::TargetChanged);
    };
    if (action.id(), action.version()) != (SORT_ID, 1)
        || catalog.bindings().inputs.get("table") != Some(&Input::Variable(source.clone()))
    {
        return Err(SortControlIssue::TargetChanged);
    }
    Ok(action)
}

impl NativeSortSchemaAttachment {
    pub fn stage_saved_sort_controls(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &SortConsumerVisit,
        lease: &SortSchemaLease,
        request: SortSavedStage<'_>,
    ) -> Result<StagedSavedSort, SortControlIssue> {
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument.into());
        }
        let incumbent = current_saved(draft, &request.target, &lease.table)?.clone();
        let document = draft.editor().document();
        let proof = self.authenticated_schema(document, session, visit, &lease.table, lease)?;
        let literal = build_sort_literal(document, &lease.table, &proof, request.ordered_keys)?;
        let fields = sort_authoring_fields().ok_or(SortBindingIssue::Descriptor)?;
        stage_sort_authoring(
            fields,
            &literal,
            document,
            &lease.table,
            request.destination,
            Some(&proof),
        )?;
        Ok(StagedSavedSort {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            target: request.target,
            incumbent,
            destination: request.destination.clone(),
            literal,
        })
    }

    pub fn apply_saved_sort_controls(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &SortConsumerVisit,
        lease: &SortSchemaLease,
        expected_target: &SavedTableTarget,
        staged: StagedSavedSort,
    ) -> Result<(), SortControlIssue> {
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument.into());
        }
        if !staged.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !staged.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_target != &staged.target
            || current_saved(draft, &staged.target, &lease.table)? != &staged.incumbent
        {
            return Err(SortControlIssue::TargetChanged);
        }
        let action = {
            let document = draft.editor().document();
            let proof = self.authenticated_schema(document, session, visit, &lease.table, lease)?;
            let fields = sort_authoring_fields().ok_or(SortBindingIssue::Descriptor)?;
            stage_sort_authoring(
                fields,
                &staged.literal,
                document,
                &lease.table,
                &staged.destination,
                Some(&proof),
            )?
            .into_action()
        };
        let changed = replace_saved_action(
            draft,
            &staged.target.workflow,
            staged.target.revision,
            staged.target.node_id,
            staged.incumbent,
            action,
        )
        .map_err(SortInsertIssue::Edit)?;
        if changed {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }
}
