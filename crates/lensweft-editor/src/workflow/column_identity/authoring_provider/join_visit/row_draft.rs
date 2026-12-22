//! Explicit typed synthetic source-row entry for a real dual-source Join
//! visit. Draft row tokens are UI edit identities, never actual provider
//! RowIds. Only an explicit accepted publication creates the immutable pair.

use std::{
    fmt,
    rc::{Rc, Weak},
};

use super::{
    dataset::{
        validate_synthetic_cell, MAX_ROWS_PER_SOURCE, MAX_TOTAL_CELLS, MAX_TOTAL_TEXT_BYTES,
    },
    JoinConsumerVisit, JoinDatasetError, JoinDatasetLease, JoinSourceLease,
    NativeSortSchemaAttachment, SyntheticJoinCell, SyntheticJoinRow,
};
use crate::{
    workflow::{
        column_identity::authoring_provider::{ColumnId, ColumnSpec, MetadataError},
        WorkflowDraft,
    },
    Id,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinInputSide {
    Left,
    Right,
}

impl JoinInputSide {
    fn index(self) -> usize {
        usize::from(self == Self::Right)
    }
}

/// Local editing token for one draft row. Cloning only preserves control
/// identity during repaint. No token text, construction from a value, or
/// conversion to a real RowId is available.
#[derive(Clone)]
pub struct JoinInputRowToken(Rc<()>);

impl PartialEq for JoinInputRowToken {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for JoinInputRowToken {}

impl fmt::Debug for JoinInputRowToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinInputRowToken").finish_non_exhaustive()
    }
}

/// Exact issued source column description, not an output or row identity.
pub struct JoinInputColumn {
    id: ColumnId,
    spec: ColumnSpec,
}

impl JoinInputColumn {
    pub fn id(&self) -> &ColumnId {
        &self.id
    }

    pub fn spec(&self) -> &ColumnSpec {
        &self.spec
    }
}

pub struct JoinInputRowDraft {
    token: JoinInputRowToken,
    cells: Vec<(ColumnId, Option<SyntheticJoinCell>)>,
}

impl JoinInputRowDraft {
    pub fn token(&self) -> &JoinInputRowToken {
        &self.token
    }

    /// None is an unentered cell, distinct from an explicitly chosen Null
    /// or empty Text. These are user-entered synthetic values only.
    pub fn cells(&self) -> &[(ColumnId, Option<SyntheticJoinCell>)] {
        &self.cells
    }
}

struct TableDraft {
    columns: Vec<JoinInputColumn>,
    rows: Vec<JoinInputRowDraft>,
    confirmed_empty: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JoinInputIncomplete {
    EmptySideUnconfirmed(JoinInputSide),
    Cell {
        side: JoinInputSide,
        row: JoinInputRowToken,
        column: ColumnId,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinInputDraftError {
    Authority(MetadataError),
    Dataset(JoinDatasetError),
    StaleDraft,
    UnknownRow,
    UnknownColumn,
    Capacity,
    NotEmpty,
    Incomplete,
}

impl From<MetadataError> for JoinInputDraftError {
    fn from(error: MetadataError) -> Self {
        Self::Authority(error)
    }
}

impl From<JoinDatasetError> for JoinInputDraftError {
    fn from(error: JoinDatasetError) -> Self {
        Self::Dataset(error)
    }
}

/// Uncommitted manual row data, pinned to exact visit, source lease and the
/// dataset slot observed when opened. It never owns authentic data authority.
pub struct JoinInputDraft {
    visit: Weak<()>,
    lease: Weak<()>,
    prior: Option<Weak<()>>,
    sources: [Id; 2],
    tables: [TableDraft; 2],
}

impl JoinInputDraft {
    pub fn sources(&self) -> [&Id; 2] {
        self.sources.each_ref()
    }

    pub fn columns(&self, side: JoinInputSide) -> &[JoinInputColumn] {
        &self.tables[side.index()].columns
    }

    pub fn rows(&self, side: JoinInputSide) -> &[JoinInputRowDraft] {
        &self.tables[side.index()].rows
    }

    pub fn is_confirmed_empty(&self, side: JoinInputSide) -> bool {
        self.tables[side.index()].confirmed_empty
    }

    /// Explicit Add Row starts with unentered cells only. It does not
    /// allocate even one real provider RowId or publish an empty value.
    pub fn add_row(
        &mut self,
        side: JoinInputSide,
    ) -> Result<JoinInputRowToken, JoinInputDraftError> {
        let index = side.index();
        let count: usize = self
            .tables
            .iter()
            .map(|table| table.rows.len() * table.columns.len())
            .sum();
        if self.tables[index].rows.len() >= MAX_ROWS_PER_SOURCE
            || count + self.tables[index].columns.len() > MAX_TOTAL_CELLS
        {
            return Err(JoinInputDraftError::Capacity);
        }
        let table = &mut self.tables[index];
        let token = JoinInputRowToken(Rc::new(()));
        table.rows.push(JoinInputRowDraft {
            token: token.clone(),
            cells: table
                .columns
                .iter()
                .map(|column| (column.id.clone(), None))
                .collect(),
        });
        table.confirmed_empty = false;
        Ok(token)
    }

    fn find_row(
        &self,
        side: JoinInputSide,
        row: &JoinInputRowToken,
    ) -> Result<usize, JoinInputDraftError> {
        self.tables[side.index()]
            .rows
            .iter()
            .position(|candidate| candidate.token == *row)
            .ok_or(JoinInputDraftError::UnknownRow)
    }

    /// A removal is only a draft edit. Dropping the draft keeps an existing
    /// already-published pair intact. Empty-table intent must be explicit.
    pub fn remove_row(
        &mut self,
        side: JoinInputSide,
        row: &JoinInputRowToken,
    ) -> Result<(), JoinInputDraftError> {
        let position = self.find_row(side, row)?;
        let table = &mut self.tables[side.index()];
        table.rows.remove(position);
        table.confirmed_empty = false;
        Ok(())
    }

    /// Order by local token, not displayed caption or a stale row ordinal.
    /// None moves to the end. A same-row target is an inert no-op.
    pub fn move_row_before(
        &mut self,
        side: JoinInputSide,
        row: &JoinInputRowToken,
        before: Option<&JoinInputRowToken>,
    ) -> Result<(), JoinInputDraftError> {
        let from = self.find_row(side, row)?;
        let len = self.tables[side.index()].rows.len();
        let to = before
            .map(|token| self.find_row(side, token))
            .transpose()?
            .unwrap_or(len);
        if from == to || from + 1 == to {
            return Ok(());
        }
        let rows = &mut self.tables[side.index()].rows;
        let moved = rows.remove(from);
        rows.insert(if from < to { to - 1 } else { to }, moved);
        Ok(())
    }

    /// An explicit empty synthetic table is legitimate. Never infer this
    /// intent from a blank initial form or after removal of the last row.
    pub fn confirm_empty(&mut self, side: JoinInputSide) -> Result<(), JoinInputDraftError> {
        let table = &mut self.tables[side.index()];
        if !table.rows.is_empty() {
            return Err(JoinInputDraftError::NotEmpty);
        }
        table.confirmed_empty = true;
        Ok(())
    }

    pub fn clear_empty_confirmation(&mut self, side: JoinInputSide) {
        self.tables[side.index()].confirmed_empty = false;
    }

    /// Set or clear a cell by its actual issued ColumnId and local row token.
    /// All validation occurs before replacing the previous draft value.
    pub fn set_cell(
        &mut self,
        side: JoinInputSide,
        row: &JoinInputRowToken,
        column: &ColumnId,
        value: Option<SyntheticJoinCell>,
    ) -> Result<(), JoinInputDraftError> {
        let index = side.index();
        let row_index = self.find_row(side, row)?;
        let table = &self.tables[index];
        let column_index = table
            .columns
            .iter()
            .position(|candidate| &candidate.id == column)
            .ok_or(JoinInputDraftError::UnknownColumn)?;
        if let Some(cell) = &value {
            validate_synthetic_cell(&table.columns[column_index].spec, cell)?;
        }

        // Scale only over bounded draft cells. Count all other text bytes
        // exactly and do not mutate if the replacement would exceed capacity.
        let text_bytes = |cell: &Option<SyntheticJoinCell>| match cell {
            Some(SyntheticJoinCell::Text(text)) => text.len(),
            _ => 0,
        };
        let existing: usize = self
            .tables
            .iter()
            .flat_map(|table| &table.rows)
            .flat_map(|row| &row.cells)
            .map(|(_, cell)| text_bytes(cell))
            .sum();
        let prior = text_bytes(&table.rows[row_index].cells[column_index].1);
        if existing - prior + text_bytes(&value) > MAX_TOTAL_TEXT_BYTES {
            return Err(JoinInputDraftError::Capacity);
        }
        self.tables[index].rows[row_index].cells[column_index].1 = value;
        Ok(())
    }

    /// Content-free first missing-cell/explicit-empty diagnostic in actual
    /// draft order, to focus the existing native control safely.
    pub fn first_incomplete(&self) -> Option<JoinInputIncomplete> {
        for side in [JoinInputSide::Left, JoinInputSide::Right] {
            let table = &self.tables[side.index()];
            if table.rows.is_empty() && !table.confirmed_empty {
                return Some(JoinInputIncomplete::EmptySideUnconfirmed(side));
            }
            for row in &table.rows {
                if let Some((column, _)) = row.cells.iter().find(|(_, cell)| cell.is_none()) {
                    return Some(JoinInputIncomplete::Cell {
                        side,
                        row: row.token.clone(),
                        column: column.clone(),
                    });
                }
            }
        }
        None
    }

    fn completed_rows(&self) -> Result<[Vec<SyntheticJoinRow>; 2], JoinInputDraftError> {
        if self.first_incomplete().is_some() {
            return Err(JoinInputDraftError::Incomplete);
        }
        let convert = |table: &TableDraft| -> Result<Vec<SyntheticJoinRow>, JoinInputDraftError> {
            table
                .rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|(column, value)| {
                            value
                                .clone()
                                .map(|cell| (column.clone(), cell))
                                .ok_or(JoinInputDraftError::Incomplete)
                        })
                        .collect::<Result<SyntheticJoinRow, JoinInputDraftError>>()
                })
                .collect()
        };
        Ok([convert(&self.tables[0])?, convert(&self.tables[1])?])
    }
}

impl NativeSortSchemaAttachment {
    /// Explicitly open an inert row-entry form on real two-source metadata.
    /// No actual source values are loaded and no empty pair is created.
    pub fn begin_join_input_draft(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
    ) -> Result<JoinInputDraft, JoinInputDraftError> {
        self.join_schemas(draft, session, visit, lease)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        let schemas = [
            self.describe_schema(doc, session, left)?,
            self.describe_schema(doc, session, right)?,
        ];
        if schemas.iter().any(|schema| {
            schema.columns().is_empty()
                || schema
                    .columns()
                    .iter()
                    .any(|column| !column.spec().available)
        }) {
            return Err(JoinDatasetError::InvalidColumn.into());
        }
        Ok(JoinInputDraft {
            visit: Rc::downgrade(&visit.live),
            lease: Rc::downgrade(&lease.identity),
            prior: visit.dataset.input_epoch(),
            sources: visit.sources.clone(),
            tables: schemas.map(|schema| TableDraft {
                columns: schema
                    .columns()
                    .iter()
                    .map(|column| JoinInputColumn {
                        id: column.id().clone(),
                        spec: column.spec().clone(),
                    })
                    .collect(),
                rows: Vec::new(),
                confirmed_empty: false,
            }),
        })
    }

    /// Native paint/activation can recheck this exact opening context; an
    /// independently minted lease, replacement dataset or stale schema cannot
    /// refresh the captured row-entry draft.
    pub fn validate_join_input_draft(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        input: &JoinInputDraft,
    ) -> Result<(), JoinInputDraftError> {
        if !input.visit.ptr_eq(&Rc::downgrade(&visit.live))
            || !input.lease.ptr_eq(&Rc::downgrade(&lease.identity))
        {
            return Err(JoinInputDraftError::Authority(
                MetadataError::ForeignSession,
            ));
        }
        self.join_schemas(draft, session, visit, lease)?;
        let current = visit.dataset.input_epoch();
        let same = match (&input.prior, current) {
            (None, None) => true,
            (Some(prior), Some(current)) => prior.ptr_eq(&current),
            _ => false,
        };
        if !same {
            return Err(JoinInputDraftError::StaleDraft);
        }
        Ok(())
    }

    /// User explicitly commits two complete synthetic tables. Revalidate
    /// current metadata/visit/lease and prior dataset slot, then delegate
    /// actual bounded publication and issuer allocation. On failure the
    /// draft and previous live dataset/result stay unchanged.
    pub fn publish_join_input_draft(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &mut JoinConsumerVisit,
        lease: &JoinSourceLease,
        input: &JoinInputDraft,
    ) -> Result<JoinDatasetLease, JoinInputDraftError> {
        self.validate_join_input_draft(draft, session, visit, lease, input)?;
        let rows = input.completed_rows()?;
        self.publish_synthetic_join_inputs(draft, session, visit, lease, rows)
            .map_err(Into::into)
    }
}
