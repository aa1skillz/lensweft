//! Synthetic, in-memory Join dataset custody. This does not admit a workflow
//! action, read files or reinterpret descriptive metadata as row authority.
//! Only the installed issuer and its current dual-source Join visit may
//! ingest actual synthetic rows or publish a matched/diagnostic pair.

use std::{
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};

use super::{JoinConsumerVisit, JoinInputSide, JoinOptions, JoinProjectionError, JoinSourceLease};
use crate::{
    workflow::{
        column_identity::authoring_provider::{
            ColumnId, ColumnMetadata, ColumnSpec, MetadataError, NativeSortSchemaAttachment,
            SchemaId, SchemaRevision, TableMetadata,
        },
        WorkflowDraft,
    },
    Date, Id, Scalar,
};

// Conservative run-local capacity. Reject the whole request; never truncate.
pub(super) const MAX_ROWS_PER_SOURCE: usize = 256;
pub(super) const MAX_TOTAL_CELLS: usize = 8192;
pub(super) const MAX_TOTAL_TEXT_BYTES: usize = 64 * 1024;
pub(super) const MAX_CELL_TEXT_BYTES: usize = 8192;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyntheticJoinCell {
    Text(String),
    Boolean(bool),
    Date(Date),
    Null,
}

/// Actual cell values keyed by existing issuer ColumnIds, not captions or
/// ordinals. No public row-ID or snapshot-ID input exists.
pub type SyntheticJoinRow = Vec<(ColumnId, SyntheticJoinCell)>;

#[derive(Debug, Eq, PartialEq)]
pub struct JoinRowId(String);

impl JoinRowId {
    fn issued(namespace: &Id, serial: u64) -> Self {
        Self(format!("row_{}_{serial:016x}", namespace.as_str()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct JoinDatasetSnapshotRevision(String);

impl JoinDatasetSnapshotRevision {
    fn issued(namespace: &Id, serial: u64) -> Self {
        Self(format!("snapshot_{}_{serial:016x}", namespace.as_str()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Non-clone receipt, not proof. Old leases are retired by replacement or
/// scope change, even when the caller keeps the receipt.
pub struct JoinDatasetLease {
    pub(super) epoch: Weak<()>,
}

pub type JoinDatasetSourceIds<'a> = [(&'a JoinDatasetSnapshotRevision, Vec<&'a JoinRowId>); 2];

pub struct SyntheticJoinRequest<'a> {
    pub dataset: &'a JoinDatasetLease,
    pub destinations: [&'a Id; 2],
    pub options: &'a JoinOptions,
}

/// Coordinator's cooperative fence belongs to the original run. It can
/// suppress publication; it cannot grant access or replace any proof.
pub struct CheckedSyntheticJoinRequest<'a, F> {
    pub action: SyntheticJoinRequest<'a>,
    pub check: F,
}

pub struct JoinDatasetResultLease {
    pub(super) input_epoch: Weak<()>,
    pub(super) result_epoch: Weak<()>,
}

pub struct JoinDatasetRow {
    id: JoinRowId,
    cells: Vec<SyntheticJoinCell>,
}

impl JoinDatasetRow {
    pub fn id(&self) -> &JoinRowId {
        &self.id
    }

    /// Output cells in the associated issued schema order. Source values are
    /// never exposed through the diagnostics table.
    pub fn cells(&self) -> &[SyntheticJoinCell] {
        &self.cells
    }
}

pub struct JoinDatasetTable {
    destination: Id,
    schema: TableMetadata,
    rows: Vec<JoinDatasetRow>,
}

impl JoinDatasetTable {
    pub fn destination(&self) -> &Id {
        &self.destination
    }

    pub fn schema(&self) -> &TableMetadata {
        &self.schema
    }

    pub fn rows(&self) -> &[JoinDatasetRow] {
        &self.rows
    }

    /// Lookup by actual output identities, not displayed headings or row indices.
    /// A source or sibling output identity has no meaning in this table.
    pub fn row_by_id(&self, row: &JoinRowId) -> Option<&JoinDatasetRow> {
        self.rows.iter().find(|candidate| candidate.id() == row)
    }

    pub fn cell_by_id(&self, row: &JoinRowId, column: &ColumnId) -> Option<&SyntheticJoinCell> {
        let index = self
            .schema
            .columns()
            .iter()
            .position(|candidate| candidate.id() == column)?;
        self.row_by_id(row)?.cells().get(index)
    }
}

pub struct JoinDatasetResult {
    matched: JoinDatasetTable,
    unmatched: JoinDatasetTable,
}

impl JoinDatasetResult {
    pub fn matched(&self) -> &JoinDatasetTable {
        &self.matched
    }

    pub fn unmatched(&self) -> &JoinDatasetTable {
        &self.unmatched
    }
}

/// Content-free typed diagnostic: both identities were issued by the original
/// source/result publisher. Neither is a new, reconstructed or persisted RowId.
pub struct JoinDiagnosticView<'a> {
    output_row: &'a JoinRowId,
    source_table: &'a Id,
    source_row: &'a JoinRowId,
    side: JoinInputSide,
}

impl<'a> JoinDiagnosticView<'a> {
    pub fn output_row(&self) -> &'a JoinRowId {
        self.output_row
    }
    pub fn source_table(&self) -> &'a Id {
        self.source_table
    }
    pub fn source_row(&self) -> &'a JoinRowId {
        self.source_row
    }
    pub fn side(&self) -> JoinInputSide {
        self.side
    }
    pub fn reason(&self) -> &'static str {
        "no_match"
    }
}

/// Synchronous read-only projection from an authenticated immutable result.
/// Future native tables may use keyed cell access, but no new provider or
/// external-data authority can be constructed from this view.
pub struct JoinResultInspection<'a> {
    result: &'a JoinDatasetResult,
    sources: &'a [SourceSnapshot; 2],
}

impl<'a> JoinResultInspection<'a> {
    pub fn result(&self) -> &'a JoinDatasetResult {
        self.result
    }

    /// Resolve only an actual diagnostic output row against the original
    /// immutable source pair. The stored Text row_id is never converted into
    /// an opaque ID; the exact original source object is returned.
    pub fn diagnostic(&self, output: &JoinRowId) -> Option<JoinDiagnosticView<'a>> {
        let row = self.result.unmatched().row_by_id(output)?;
        let [SyntheticJoinCell::Text(side), SyntheticJoinCell::Text(source_id), SyntheticJoinCell::Text(reason)] =
            row.cells()
        else {
            return None;
        };
        if reason != "no_match" {
            return None;
        }
        let (side, source) = match side.as_str() {
            "left" => (JoinInputSide::Left, &self.sources[0]),
            "right" => (JoinInputSide::Right, &self.sources[1]),
            _ => return None,
        };
        let original = source
            .rows
            .iter()
            .find(|candidate| candidate.id().as_str() == source_id)?;
        Some(JoinDiagnosticView {
            output_row: row.id(),
            source_table: &source.table,
            source_row: original.id(),
            side,
        })
    }
}

/// The two actual published outputs. A side is not a table ID or a grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinResultSide {
    Matched,
    Unmatched,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinProjectionSelectionError {
    InvalidRow,
    InvalidColumn,
    DuplicateRow,
    DuplicateColumn,
    Capacity,
}

/// A bounded synchronous viewport selection over a sealed, immutable output.
/// No rows, columns, or IDs are minted, and it is not a DataTable provider.
/// Renderers can order stable selected rows/columns without depending on a
/// screen index as identity. Dropping the view leaves the result unchanged.
pub struct JoinResultProjection<'a> {
    table: &'a JoinDatasetTable,
    side: JoinResultSide,
    columns: Vec<&'a ColumnMetadata>,
    rows: Vec<&'a JoinRowId>,
}

impl<'a> JoinResultProjection<'a> {
    pub fn destination(&self) -> &'a Id {
        self.table.destination()
    }
    pub fn schema(&self) -> &'a TableMetadata {
        self.table.schema()
    }
    pub fn side(&self) -> JoinResultSide {
        self.side
    }
    pub fn columns(&self) -> &[&'a ColumnMetadata] {
        &self.columns
    }
    pub fn rows(&self) -> &[&'a JoinRowId] {
        &self.rows
    }

    /// Only selected actual identities may address a cell in this projection.
    pub fn cell(&self, row: &JoinRowId, column: &ColumnId) -> Option<&'a SyntheticJoinCell> {
        if !self.rows.contains(&row)
            || !self
                .columns
                .iter()
                .any(|candidate| candidate.id() == column)
        {
            return None;
        }
        self.table.cell_by_id(row, column)
    }
}

impl<'a> JoinResultInspection<'a> {
    /// Select a grid projection using actual stable output IDs in the exact
    /// desired display order. Empty rows are valid for an empty viewport;
    /// duplicate or unrelated rows/columns refuse atomically. The view is
    /// synchronous, borrowed from the original inspection's live result.
    pub fn project(
        &self,
        side: JoinResultSide,
        rows: &[&JoinRowId],
        columns: &[&ColumnId],
    ) -> Result<JoinResultProjection<'a>, JoinProjectionSelectionError> {
        use JoinProjectionSelectionError as E;
        let table = match side {
            JoinResultSide::Matched => self.result.matched(),
            JoinResultSide::Unmatched => self.result.unmatched(),
        };
        if rows.len() > table.rows().len()
            || columns.len() > table.schema().columns().len()
            || rows
                .len()
                .checked_mul(columns.len())
                .is_none_or(|cells| cells > MAX_TOTAL_CELLS)
        {
            return Err(E::Capacity);
        }
        let mut seen_rows = HashSet::new();
        let rows = rows
            .iter()
            .map(|id| {
                let row = table.row_by_id(id).ok_or(E::InvalidRow)?;
                if !seen_rows.insert(row.id().as_str()) {
                    return Err(E::DuplicateRow);
                }
                Ok(row.id())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut seen_columns = HashSet::new();
        let columns = columns
            .iter()
            .map(|id| {
                let column = table
                    .schema()
                    .columns()
                    .iter()
                    .find(|column| column.id() == *id)
                    .ok_or(E::InvalidColumn)?;
                if !seen_columns.insert(column.id()) {
                    return Err(E::DuplicateColumn);
                }
                Ok(column)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(JoinResultProjection {
            table,
            side,
            columns,
            rows,
        })
    }
}

struct SourceSnapshot {
    table: Id,
    schema: SchemaId,
    schema_revision: SchemaRevision,
    revision: JoinDatasetSnapshotRevision,
    rows: Vec<JoinDatasetRow>,
}

struct SourcePair {
    epoch: Rc<()>,
    sources: [SourceSnapshot; 2],
}

struct PublishedPair {
    epoch: Rc<()>,
    data: JoinDatasetResult,
    // Key choices and destinations that actually produced this pair. This
    // sealed context prevents using a genuine result from different keys.
    keys: Vec<(
        crate::workflow::column_identity::ColumnRef,
        crate::workflow::column_identity::ColumnRef,
    )>,
}

/// Only a genuine NativeSortSchemaAttachment method can populate this
/// private state inside a non-clone, issuer-bound dual-source visit.
#[derive(Default)]
pub(super) struct JoinDatasetState {
    inputs: Option<SourcePair>,
    result: Option<PublishedPair>,
}

impl JoinDatasetState {
    /// A draft may replace only the dataset it observed when it opened.
    /// This is a weak edit fence, not a dataset lease or row authority.
    pub(super) fn input_epoch(&self) -> Option<Weak<()>> {
        self.inputs.as_ref().map(|pair| Rc::downgrade(&pair.epoch))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinDatasetError {
    Metadata(MetadataError),
    Projection(JoinProjectionError),
    Capacity,
    InvalidCell,
    InvalidColumn,
    StaleDataset,
    DuplicateKey,
    ConfigurationChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinDatasetRunError<E> {
    Dataset(JoinDatasetError),
    Interrupted(E),
}

impl<E> From<JoinDatasetError> for JoinDatasetRunError<E> {
    fn from(error: JoinDatasetError) -> Self {
        Self::Dataset(error)
    }
}

impl<E> From<JoinProjectionError> for JoinDatasetRunError<E> {
    fn from(error: JoinProjectionError) -> Self {
        Self::Dataset(error.into())
    }
}

impl<E> From<MetadataError> for JoinDatasetRunError<E> {
    fn from(error: MetadataError) -> Self {
        Self::Dataset(error.into())
    }
}

impl From<MetadataError> for JoinDatasetError {
    fn from(error: MetadataError) -> Self {
        Self::Metadata(error)
    }
}

impl From<JoinProjectionError> for JoinDatasetError {
    fn from(error: JoinProjectionError) -> Self {
        Self::Projection(error)
    }
}

#[derive(Default)]
struct Capacity {
    cells: usize,
    text_bytes: usize,
}

impl Capacity {
    fn charge(&mut self, cell: &SyntheticJoinCell) -> Result<(), JoinDatasetError> {
        self.cells += 1;
        if self.cells > MAX_TOTAL_CELLS {
            return Err(JoinDatasetError::Capacity);
        }
        if let SyntheticJoinCell::Text(text) = cell {
            if text.len() > MAX_CELL_TEXT_BYTES {
                return Err(JoinDatasetError::Capacity);
            }
            self.text_bytes = self
                .text_bytes
                .checked_add(text.len())
                .ok_or(JoinDatasetError::Capacity)?;
            if self.text_bytes > MAX_TOTAL_TEXT_BYTES {
                return Err(JoinDatasetError::Capacity);
            }
        }
        Ok(())
    }
}

/// Shared primitive-cell validation for the inert row-entry draft and actual
/// source publication. The issuer still checks exact live schema and IDs.
pub(super) fn validate_synthetic_cell(
    spec: &ColumnSpec,
    cell: &SyntheticJoinCell,
) -> Result<(), JoinDatasetError> {
    if !spec.available {
        return Err(JoinDatasetError::InvalidColumn);
    }
    let valid = match (cell, spec.kind) {
        (SyntheticJoinCell::Null, _) => spec.nullable,
        (SyntheticJoinCell::Text(_), Scalar::Text)
        | (SyntheticJoinCell::Boolean(_), Scalar::Boolean)
        | (SyntheticJoinCell::Date(_), Scalar::Date) => true,
        _ => false,
    };
    if !valid {
        return Err(JoinDatasetError::InvalidCell);
    }
    if matches!(cell, SyntheticJoinCell::Text(text) if text.len() > MAX_CELL_TEXT_BYTES) {
        return Err(JoinDatasetError::Capacity);
    }
    Ok(())
}

fn checked_rows(
    schema: &TableMetadata,
    rows: Vec<SyntheticJoinRow>,
    budget: &mut Capacity,
) -> Result<Vec<Vec<SyntheticJoinCell>>, JoinDatasetError> {
    if rows.len() > MAX_ROWS_PER_SOURCE {
        return Err(JoinDatasetError::Capacity);
    }
    let columns = schema.columns();
    rows.into_iter()
        .map(|row| {
            if row.len() != columns.len() {
                return Err(JoinDatasetError::InvalidColumn);
            }
            let mut cells = HashMap::new();
            for (id, value) in row {
                if cells.insert(id, value).is_some() {
                    return Err(JoinDatasetError::InvalidColumn);
                }
            }
            columns
                .iter()
                .map(|column| {
                    let cell = cells
                        .remove(column.id())
                        .ok_or(JoinDatasetError::InvalidColumn)?;
                    validate_synthetic_cell(column.spec(), &cell)?;
                    budget.charge(&cell)?;
                    Ok(cell)
                })
                .collect()
        })
        .collect()
}

fn fresh_pair<'a>(
    visit: &'a JoinConsumerVisit,
    receipt: &JoinDatasetLease,
    schemas: [&TableMetadata; 2],
) -> Result<&'a SourcePair, JoinDatasetError> {
    let pair = visit
        .dataset
        .inputs
        .as_ref()
        .ok_or(JoinDatasetError::StaleDataset)?;
    if !receipt.epoch.ptr_eq(&Rc::downgrade(&pair.epoch))
        || pair
            .sources
            .iter()
            .zip(schemas)
            .zip(&visit.sources)
            .any(|((source, schema), table)| {
                &source.table != table
                    || &source.schema != schema.id()
                    || &source.schema_revision != schema.revision()
            })
    {
        return Err(JoinDatasetError::StaleDataset);
    }
    Ok(pair)
}

fn key_indices<'a>(
    schema: &TableMetadata,
    keys: impl Iterator<Item = &'a crate::workflow::column_identity::ColumnRef>,
) -> Result<Vec<usize>, JoinDatasetError> {
    keys.map(|key| {
        schema
            .columns()
            .iter()
            .position(|column| key.matches_column_id(column.id().as_str()))
            .ok_or(JoinDatasetError::InvalidColumn)
    })
    .collect()
}

fn keyed<'a, E>(
    rows: &'a [JoinDatasetRow],
    indices: &[usize],
    check: &mut impl FnMut() -> Result<(), E>,
) -> Result<HashMap<Vec<&'a str>, usize>, JoinDatasetRunError<E>> {
    let mut index = HashMap::new();
    for (position, row) in rows.iter().enumerate() {
        check().map_err(JoinDatasetRunError::Interrupted)?;
        let key = indices
            .iter()
            .map(|&i| match &row.cells[i] {
                SyntheticJoinCell::Text(text) => Ok(text.as_str()),
                _ => Err(JoinDatasetError::InvalidCell),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if index.insert(key, position).is_some() {
            return Err(JoinDatasetError::DuplicateKey.into());
        }
    }
    Ok(index)
}

fn diagnostic(side: &'static str, row: &JoinDatasetRow) -> Vec<SyntheticJoinCell> {
    vec![
        SyntheticJoinCell::Text(side.into()),
        SyntheticJoinCell::Text(row.id.as_str().into()),
        SyntheticJoinCell::Text("no_match".into()),
    ]
}

fn issue_row(
    namespace: &Id,
    serials: &mut impl Iterator<Item = u64>,
    cells: Vec<SyntheticJoinCell>,
) -> JoinDatasetRow {
    JoinDatasetRow {
        id: JoinRowId::issued(namespace, serials.next().expect("reserved row ID")),
        cells,
    }
}

fn issue_table(
    namespace: &Id,
    serials: &mut impl Iterator<Item = u64>,
    destination: Id,
    specs: Vec<ColumnSpec>,
    cells: Vec<Vec<SyntheticJoinCell>>,
) -> JoinDatasetTable {
    let id = SchemaId::issued(namespace, serials.next().expect("reserved schema ID"));
    let revision =
        SchemaRevision::issued(namespace, serials.next().expect("reserved schema revision"));
    let columns = specs
        .into_iter()
        .map(|spec| ColumnMetadata {
            id: ColumnId::issued(namespace, serials.next().expect("reserved column ID")),
            spec,
        })
        .collect();
    JoinDatasetTable {
        destination,
        schema: TableMetadata {
            id,
            revision,
            columns,
        },
        rows: cells
            .into_iter()
            .map(|cells| issue_row(namespace, serials, cells))
            .collect(),
    }
}

impl NativeSortSchemaAttachment {
    /// Explicit synthetic input creation on the currently installed native
    /// issuer. Both actual row collections are validated against independently
    /// authenticated source schemas before any identity allocation. Source
    /// replacement retires the entire previous pair and its published result.
    pub fn publish_synthetic_join_inputs(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &mut JoinConsumerVisit,
        lease: &JoinSourceLease,
        rows: [Vec<SyntheticJoinRow>; 2],
    ) -> Result<JoinDatasetLease, JoinDatasetError> {
        self.join_schemas(draft, session, visit, lease)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        let a = self.describe_schema(doc, session, left)?;
        let b = self.describe_schema(doc, session, right)?;
        let pins = [
            (a.id().clone(), a.revision().clone()),
            (b.id().clone(), b.revision().clone()),
        ];
        let mut budget = Capacity::default();
        let [a_rows, b_rows] = rows;
        let rows = [
            checked_rows(a, a_rows, &mut budget)?,
            checked_rows(b, b_rows, &mut budget)?,
        ];
        let count = 2 + rows.iter().map(Vec::len).sum::<usize>();
        let issuer = &mut self.authority.issuer;
        let first = issuer.reserve(count as u64)?;
        let namespace = issuer.provider_id();
        let mut serials = first..;
        let epoch = Rc::new(());
        // Assign after validation with one bounded reservation; application
        // IDs are allocated on actual row ingestion, not inferred from data.
        let mut items = visit.sources.clone().into_iter().zip(pins).zip(rows);
        let mut make = || {
            let ((table, (schema, schema_revision)), rows) =
                items.next().expect("ordered source pair");
            SourceSnapshot {
                table,
                schema,
                schema_revision,
                revision: JoinDatasetSnapshotRevision::issued(
                    namespace,
                    serials.next().expect("reserved snapshot revision"),
                ),
                rows: rows
                    .into_iter()
                    .map(|cells| issue_row(namespace, &mut serials, cells))
                    .collect(),
            }
        };
        let sources = [make(), make()];
        let receipt = JoinDatasetLease {
            epoch: Rc::downgrade(&epoch),
        };
        visit.dataset = JoinDatasetState {
            inputs: Some(SourcePair { epoch, sources }),
            result: None,
        };
        Ok(receipt)
    }

    /// Native form availability is gated by the actual current input pair;
    /// do not enumerate rows or return reusable authority to UI paint.
    pub(super) fn verify_join_dataset(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
    ) -> Result<(), JoinDatasetError> {
        self.join_schemas(draft, session, visit, lease)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        fresh_pair(
            visit,
            dataset,
            [
                self.describe_schema(doc, session, left)?,
                self.describe_schema(doc, session, right)?,
            ],
        )?;
        Ok(())
    }

    /// Observe only actual source identity and snapshot revision; no source
    /// cell values leak through this issuer-checked diagnostic accessor.
    pub fn synthetic_join_source_ids<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
    ) -> Result<JoinDatasetSourceIds<'a>, JoinDatasetError> {
        self.join_schemas(draft, session, visit, lease)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        let pair = fresh_pair(
            visit,
            dataset,
            [
                self.describe_schema(doc, session, left)?,
                self.describe_schema(doc, session, right)?,
            ],
        )?;
        Ok(pair.sources.each_ref().map(|source| {
            (
                &source.revision,
                source.rows.iter().map(|row| &row.id).collect(),
            )
        }))
    }

    /// Pure matched+unmatched publication on an actual immutable synthetic pair.
    /// All inputs, keys, destinations, metadata and one-to-one cardinality
    /// are checked before minting independently issued output identities.
    /// No workflow action insertion or general Runtime admission is involved.
    pub fn publish_synthetic_join_result(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &mut JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: SyntheticJoinRequest<'_>,
    ) -> Result<JoinDatasetResultLease, JoinDatasetError> {
        match self.publish_synthetic_join_result_checked(
            draft,
            session,
            visit,
            lease,
            CheckedSyntheticJoinRequest {
                action: request,
                check: || Ok::<_, std::convert::Infallible>(()),
            },
        ) {
            Ok(receipt) => Ok(receipt),
            Err(JoinDatasetRunError::Dataset(error)) => Err(error),
            Err(JoinDatasetRunError::Interrupted(never)) => match never {},
        }
    }

    /// Cooperative pure evaluation for a coordinator holding this exact live
    /// synthetic dataset. The original fence is checked throughout the
    /// bounded operation and immediately before its sole allocation/publication
    /// boundary. No output or issuer allocation survives an interruption.
    pub fn publish_synthetic_join_result_checked<E>(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &mut JoinConsumerVisit,
        lease: &JoinSourceLease,
        request: CheckedSyntheticJoinRequest<'_, impl FnMut() -> Result<(), E>>,
    ) -> Result<JoinDatasetResultLease, JoinDatasetRunError<E>> {
        let CheckedSyntheticJoinRequest {
            action:
                SyntheticJoinRequest {
                    dataset,
                    destinations,
                    options,
                },
            mut check,
        } = request;
        check().map_err(JoinDatasetRunError::Interrupted)?;
        let projection =
            self.join_declared_projection(draft, session, visit, lease, destinations, options)?;
        check().map_err(JoinDatasetRunError::Interrupted)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        let left_schema = self.describe_schema(doc, session, left)?;
        let right_schema = self.describe_schema(doc, session, right)?;
        let pair = fresh_pair(visit, dataset, [left_schema, right_schema])?;
        let [left_source, right_source] = &pair.sources;

        let left_keys = key_indices(left_schema, options.paired_keys().map(|(key, _)| key))?;
        let right_keys = key_indices(right_schema, options.paired_keys().map(|(_, key)| key))?;
        let left_index = keyed(&left_source.rows, &left_keys, &mut check)?;
        let right_index = keyed(&right_source.rows, &right_keys, &mut check)?;
        let mut left_row_keys = vec![Vec::new(); left_source.rows.len()];
        for (key, index) in left_index {
            check().map_err(JoinDatasetRunError::Interrupted)?;
            left_row_keys[index] = key;
        }
        let retained_right: Vec<_> = (0..right_schema.columns().len())
            .filter(|position| !right_keys.contains(position))
            .collect();
        let specs = projection
            .iter()
            .map(|column| column.column().spec().clone())
            .collect::<Vec<_>>();
        let diagnostic_specs = ["side", "row_id", "reason"]
            .into_iter()
            .map(|caption| ColumnSpec {
                caption: caption.into(),
                kind: Scalar::Text,
                nullable: false,
                available: true,
            })
            .collect::<Vec<_>>();
        let mut matched = Vec::new();
        let mut unmatched = Vec::new();
        let mut used_right = HashSet::new();
        let mut budget = Capacity::default();
        for (left_row, key) in left_source.rows.iter().zip(left_row_keys) {
            check().map_err(JoinDatasetRunError::Interrupted)?;
            let Some(&right_position) = right_index.get(&key) else {
                unmatched.push(diagnostic("left", left_row));
                continue;
            };
            used_right.insert(right_position);
            let right_row = &right_source.rows[right_position];
            let cells = left_row
                .cells
                .iter()
                .chain(retained_right.iter().map(|&index| &right_row.cells[index]))
                .map(|cell| {
                    check().map_err(JoinDatasetRunError::Interrupted)?;
                    budget.charge(cell)?;
                    Ok(cell.clone())
                })
                .collect::<Result<Vec<_>, JoinDatasetRunError<E>>>()?;
            matched.push(cells);
        }
        for (position, row) in right_source.rows.iter().enumerate() {
            check().map_err(JoinDatasetRunError::Interrupted)?;
            if !used_right.contains(&position) {
                unmatched.push(diagnostic("right", row));
            }
        }
        for row in &unmatched {
            for cell in row {
                check().map_err(JoinDatasetRunError::Interrupted)?;
                budget.charge(cell)?;
            }
        }

        // Last cooperative veto before any actual result ID or slot mutation.
        check().map_err(JoinDatasetRunError::Interrupted)?;
        // All fallible validation is complete. Reserve both schemas, both
        // schema revisions, all columns and all actual result row IDs once.
        let count = 4 + specs.len() + diagnostic_specs.len() + matched.len() + unmatched.len();
        let issuer = &mut self.authority.issuer;
        let first = issuer.reserve(count as u64)?;
        let namespace = issuer.provider_id();
        let mut serials = first..;
        let [matched_id, unmatched_id] = destinations;
        let data = JoinDatasetResult {
            matched: issue_table(namespace, &mut serials, matched_id.clone(), specs, matched),
            unmatched: issue_table(
                namespace,
                &mut serials,
                unmatched_id.clone(),
                diagnostic_specs,
                unmatched,
            ),
        };
        let epoch = Rc::new(());
        let receipt = JoinDatasetResultLease {
            input_epoch: dataset.epoch.clone(),
            result_epoch: Rc::downgrade(&epoch),
        };
        let keys = options
            .paired_keys()
            .map(|(left, right)| (left.clone(), right.clone()))
            .collect();
        visit.dataset.result = Some(PublishedPair { epoch, data, keys });
        Ok(receipt)
    }

    /// Revalidate both live source proofs and both snapshot/result receipts
    /// before lending the current result. No old pair survives replacement.
    pub fn synthetic_join_result<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
        result: &JoinDatasetResultLease,
    ) -> Result<&'a JoinDatasetResult, JoinDatasetError> {
        self.join_schemas(draft, session, visit, lease)?;
        let doc = draft.editor().document();
        let [left, right] = &visit.sources;
        let pair = fresh_pair(
            visit,
            dataset,
            [
                self.describe_schema(doc, session, left)?,
                self.describe_schema(doc, session, right)?,
            ],
        )?;
        let published = visit
            .dataset
            .result
            .as_ref()
            .ok_or(JoinDatasetError::StaleDataset)?;
        if !result.input_epoch.ptr_eq(&Rc::downgrade(&pair.epoch))
            || !result.result_epoch.ptr_eq(&Rc::downgrade(&published.epoch))
        {
            return Err(JoinDatasetError::StaleDataset);
        }
        Ok(&published.data)
    }

    /// Native result inspection is always borrowed through the exact live
    /// pair and original result receipt; no stale or alternate result survives.
    pub fn synthetic_join_inspection<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a JoinConsumerVisit,
        lease: &JoinSourceLease,
        dataset: &JoinDatasetLease,
        result: &JoinDatasetResultLease,
    ) -> Result<JoinResultInspection<'a>, JoinDatasetError> {
        let result = self.synthetic_join_result(draft, session, visit, lease, dataset, result)?;
        let pair = visit
            .dataset
            .inputs
            .as_ref()
            .ok_or(JoinDatasetError::StaleDataset)?;
        Ok(JoinResultInspection {
            result,
            sources: &pair.sources,
        })
    }

    /// Operation-bound authoring consumers may only use the current sealed
    /// published pair, and only with the exact keys/destinations that produced
    /// it. The public metadata-only route is not an admission path.
    pub(super) fn verify_join_publication(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
        action: &SyntheticJoinRequest<'_>,
        result: &JoinDatasetResultLease,
    ) -> Result<(), JoinDatasetError> {
        let data =
            self.synthetic_join_result(draft, session, visit, lease, action.dataset, result)?;
        let published = visit
            .dataset
            .result
            .as_ref()
            .ok_or(JoinDatasetError::StaleDataset)?;
        if !action
            .options
            .paired_keys()
            .eq(published.keys.iter().map(|(a, b)| (a, b)))
            || data.matched().destination() != action.destinations[0]
            || data.unmatched().destination() != action.destinations[1]
        {
            return Err(JoinDatasetError::ConfigurationChanged);
        }
        Ok(())
    }
}
