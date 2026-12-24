//! A loop over the rows of a table on the installed native issuer: insert it, or
//! let a saved loop go through other rows or columns, as one edit with one Undo.
use super::*;
use crate::workflow::column_identity::{verify_listed_columns, ColumnIdentityError, ColumnRef};
use crate::{Node, RowCell, Variable, MAX_ROW_CELLS};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowLoopTarget {
    /// `item` is a fresh Local Text for the number of the row.
    Insert {
        slot: InsertionSlot,
        node_id: Id,
        item: Variable,
    },
    /// A loop over a list becomes one over rows with this edit.
    Saved(SavedTableTarget),
}

/// One column, and the Local Text that has its cell inside the loop: a fresh one
/// or, in a saved loop, the one that it already has.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowColumn {
    pub column: ColumnRef,
    pub item: Variable,
}

pub struct RowLoopStage {
    pub target: RowLoopTarget,
    pub columns: Vec<RowColumn>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RowLoopIssue {
    Authority(MetadataError),
    /// More than `MAX_ROW_CELLS` columns.
    Count,
    /// A column is chosen twice or is no column of the table any more.
    Column(ColumnIdentityError),
    /// The step at this place is another one than the caller thinks.
    TargetChanged,
    Edit(DraftEditError),
}

impl From<MetadataError> for RowLoopIssue {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<EditError> for RowLoopIssue {
    fn from(error: EditError) -> Self {
        Self::Edit(DraftEditError::Edit(error))
    }
}

/// A checked edit that is used once and keeps no form alive.
pub struct StagedRowLoop {
    visit: Weak<()>,
    lease: Weak<()>,
    target: RowLoopTarget,
    /// The loop that a saved target had when this was staged, without its steps.
    incumbent: Option<(Id, Id, Vec<RowCell>)>,
    columns: Vec<RowColumn>,
}

fn incumbent(
    draft: &WorkflowDraft,
    target: &RowLoopTarget,
) -> Result<Option<(Id, Id, Vec<RowCell>)>, RowLoopIssue> {
    let target = match target {
        RowLoopTarget::Insert { slot, node_id, .. } => {
            check_gap(draft, slot, node_id)?;
            return Ok(None);
        }
        RowLoopTarget::Saved(target) => target,
    };
    let editor = &draft.editor;
    editor.check_target(&target.workflow, target.revision)?;
    let mut nodes = crate::all_nodes(editor.document().body());
    match nodes.find(|node| node.id() == &target.node_id) {
        Some(Node::ForEach {
            items, item, cells, ..
        }) => Ok(Some((items.clone(), item.clone(), cells.clone()))),
        _ => Err(RowLoopIssue::TargetChanged),
    }
}

/// The cells with the names of their columns, checked against the live table.
fn cells(
    draft: &WorkflowDraft,
    source: &Id,
    columns: &[RowColumn],
    proof: &AuthenticatedSchema<'_>,
) -> Result<Vec<(RowCell, Variable)>, RowLoopIssue> {
    if columns.len() > MAX_ROW_CELLS {
        return Err(RowLoopIssue::Count);
    }
    let chosen: Vec<_> = columns.iter().map(|one| one.column.clone()).collect();
    verify_listed_columns(draft.editor.document(), source, proof, &chosen)
        .map_err(RowLoopIssue::Column)?;
    let named = proof.with_names(&chosen).into_iter().zip(columns);
    let cells = named.map(|(column, one)| {
        let item = one.item.id.clone();
        (RowCell { column, item }, one.item.clone())
    });
    Ok(cells.collect())
}

impl NativeSortSchemaAttachment {
    /// Check the edit without changing the workflow. The form is open on the
    /// table through `begin_typed_table_visit`.
    pub fn stage_row_loop(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        request: RowLoopStage,
    ) -> Result<StagedRowLoop, RowLoopIssue> {
        let proof = self.typed_table_schema(draft, session, visit, lease)?;
        cells(draft, visit.source(), &request.columns, &proof)?;
        Ok(StagedRowLoop {
            visit: visit.identity(),
            lease: lease.identity(),
            incumbent: incumbent(draft, &request.target)?,
            target: request.target,
            columns: request.columns,
        })
    }

    /// Check everything again on the present workflow and columns, then make
    /// one edit. A refused edit changes nothing.
    pub fn apply_row_loop(
        &mut self,
        draft: &mut WorkflowDraft,
        session: &Rc<()>,
        visit: &TypedTableVisit,
        lease: &TypedTableLease,
        expected_target: &RowLoopTarget,
        staged: StagedRowLoop,
    ) -> Result<(), RowLoopIssue> {
        if !staged.visit.ptr_eq(&visit.identity()) || !staged.lease.ptr_eq(&lease.identity()) {
            return Err(MetadataError::ForeignSession.into());
        }
        if expected_target != &staged.target
            || incumbent(draft, &staged.target)? != staged.incumbent
        {
            return Err(RowLoopIssue::TargetChanged);
        }
        let table = visit.source().clone();
        let cells = {
            let proof = self.typed_table_schema(draft, session, visit, lease)?;
            cells(draft, &table, &staged.columns, &proof)?
        };
        let before = draft.editor.document().revision();
        let metadata = &draft.metadata;
        let mut wire_too_large = false;
        let edited = draft.editor.preflight_authoring_edit(
            |candidate| match staged.target {
                RowLoopTarget::Insert {
                    slot,
                    node_id,
                    item,
                } => {
                    let (cells, locals): (_, Vec<_>) = cells.into_iter().unzip();
                    let node = Node::ForEach {
                        id: node_id,
                        items: table,
                        item: item.id.clone(),
                        cells,
                        body: Vec::new(),
                    };
                    let locals = std::iter::once(item).chain(locals).collect();
                    candidate.insert_container(slot, node, locals)
                }
                RowLoopTarget::Saved(target) => {
                    candidate.set_loop_rows(&target.node_id, table, cells)
                }
            },
            |candidate| {
                v1::encode(candidate, metadata)
                    .map(|_| ())
                    .map_err(|error| {
                        wire_too_large = matches!(error, WorkflowError::TooLarge);
                        EditError::InvalidBinding
                    })
            },
        );
        match edited {
            Err(_) if wire_too_large => {
                return Err(RowLoopIssue::Edit(DraftEditError::WireTooLarge))
            }
            edited => edited?,
        }
        if draft.editor.document().revision() != before {
            self.finish_tabular_edit(draft);
        }
        Ok(())
    }
}
