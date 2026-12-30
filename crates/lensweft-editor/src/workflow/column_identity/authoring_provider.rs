//! Native schema descriptions and a separate sealed, inert Sort proof capability.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use crate::workflow::WorkflowDraft;
use crate::{Id, Scalar, WorkflowDocument};

use super::{readable_table, saved_column_token, AuthenticatedSchema, ColumnEvidence};
mod derived;
pub(super) use derived::is_table_step;
mod recalled;
pub use recalled::{recalled_tables, recalls_columns, BeforeLook, SavedColumn};
mod schema_change;
pub use schema_change::{
    validate_schema_definition, ColumnChange, SchemaChange, SchemaChangeOutcome,
    MAX_SESSION_SCHEMA_COLUMNS, SESSION_SCHEMA_COLUMN_KINDS,
};
mod join_visit;
pub use join_visit::{
    CheckedSyntheticJoinRequest, CompareStage, JoinApplyIssue, JoinConsumerVisit, JoinDatasetError,
    JoinDatasetLease, JoinDatasetResult, JoinDatasetResultLease, JoinDatasetRow,
    JoinDatasetRunError, JoinDatasetSnapshotRevision, JoinDatasetSourceIds, JoinDatasetTable,
    JoinDeclaredColumn, JoinDiagnosticView, JoinFormChoices, JoinFormColumnChoice,
    JoinFormSelection, JoinFormStage, JoinInputColumn, JoinInputDraft, JoinInputDraftError,
    JoinInputIncomplete, JoinInputRowDraft, JoinInputRowToken, JoinInputSide, JoinInsertionApply,
    JoinInsertionStage, JoinProjectionError, JoinProjectionSelectionError, JoinResultInspection,
    JoinResultProjection, JoinResultSide, JoinRowId, JoinSavedApply, JoinSavedFormStage,
    JoinSavedStage, JoinSourceLease, PreparedJoinForm, StagedCompare, StagedJoinInsertion,
    StagedSavedJoin, StagedTypedJoin, SyntheticJoinCell, SyntheticJoinRequest, SyntheticJoinRow,
    TypedJoinApplyIssue, TypedJoinStage,
};
mod predicate_visit;
pub use predicate_visit::{
    GroupingApplyIssue, GroupingConsumerVisit, GroupingFormStage, GroupingFormTargets,
    GroupingSavedStage, GroupingSchemaLease, GroupingStage, GroupingTargets,
    NativeGroupingOperation, NativePredicateOperation, PredicateApplyIssue, PredicateConsumerVisit,
    PredicateSavedStage, PredicateSchemaLease, PredicateStage, PredicateTargets, RowColumn,
    RowLoopIssue, RowLoopStage, RowLoopTarget, SavedTableTarget, StagedGrouping, StagedPredicate,
    StagedRowLoop, StagedSavedGrouping, StagedSavedPredicate, StagedTypedTable, StagedWire,
    TypedTableApplyIssue, TypedTableLease, TypedTableStage, TypedTableTarget, TypedTableVisit,
};
mod sort_visit;
pub use sort_visit::{
    NativeSortSchemaAttachment, SortConsumerVisit, SortControlIssue, SortSavedStage,
    StagedSavedSort,
};

const MAX_SCHEMAS: usize = 256;
const MAX_COLUMNS: usize = 512;
/// Maximum UTF-8 byte length of an authoring column name.
pub const MAX_CAPTION_BYTES: usize = 512;

macro_rules! opaque_id {
    ($name:ident, $prefix:literal) => {
        #[derive(Clone, Debug, Eq, Hash, PartialEq)]
        pub struct $name(String);

        impl $name {
            fn issued(namespace: &Id, serial: u64) -> Self {
                Self(format!(
                    concat!($prefix, "{}_{:016x}"),
                    namespace.as_str(),
                    serial
                ))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

opaque_id!(SchemaId, "schema_");
opaque_id!(SchemaRevision, "revision_");
opaque_id!(ColumnId, "column_");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColumnSpec {
    pub caption: String,
    pub kind: Scalar,
    pub nullable: bool,
    pub available: bool,
}

impl ColumnSpec {
    fn valid(&self) -> bool {
        !self.caption.is_empty()
            && self.caption.len() <= MAX_CAPTION_BYTES
            && !self.caption.chars().any(char::is_control)
    }
}

#[derive(Clone)]
pub struct ColumnMetadata {
    id: ColumnId,
    spec: ColumnSpec,
}

impl ColumnMetadata {
    pub fn id(&self) -> &ColumnId {
        &self.id
    }

    pub fn spec(&self) -> &ColumnSpec {
        &self.spec
    }

    /// The column token that a step saves for this column: its identity and
    /// its present name.
    pub fn saved_id(&self) -> String {
        saved_column_token(self.id.as_str(), &self.spec.caption)
    }
}

#[derive(Clone)]
pub struct TableMetadata {
    id: SchemaId,
    revision: SchemaRevision,
    columns: Vec<ColumnMetadata>,
}

impl TableMetadata {
    pub fn id(&self) -> &SchemaId {
        &self.id
    }

    pub fn revision(&self) -> &SchemaRevision {
        &self.revision
    }

    pub fn columns(&self) -> &[ColumnMetadata] {
        &self.columns
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetadataError {
    ForeignDocument,
    ForeignSession,
    InvalidTable,
    SchemaAlreadyRegistered,
    SchemaUnavailable,
    InvalidColumns,
    ColumnUnavailable,
    InvalidOrder,
    StaleSchema,
    Capacity,
    IssuerExhausted,
    InvalidIdentity,
}

/// Private issuer, never exported or returned as metadata proof.
struct AuthoringMetadataProvider {
    provider_id: Id,
    document: *const WorkflowDocument,
    workflow_revision: u64,
    session: Rc<()>,
    next_allocation: u64,
    tables: HashMap<Id, TableMetadata>,
    schema_lifecycle: Rc<()>,
}

static NEXT_NAMESPACE: AtomicU64 = AtomicU64::new(1);

impl AuthoringMetadataProvider {
    fn new(document: &WorkflowDocument, session: Rc<()>) -> Result<Self, MetadataError> {
        let reserved = super::saved::reserved_providers(document);
        let provider_id = loop {
            let serial = NEXT_NAMESPACE
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    value.checked_add(1)
                })
                .map_err(|_| MetadataError::IssuerExhausted)?;
            // Four of the five tokens of a saved column repeat this name, and
            // the keys of one step share 4096 bytes.
            let provider_id = Id::new(&format!("session_{serial}"))
                .map_err(|_| MetadataError::InvalidIdentity)?;
            if !reserved.contains(provider_id.as_str()) {
                break provider_id;
            }
        };
        Ok(Self {
            provider_id,
            document,
            workflow_revision: document.revision(),
            session,
            next_allocation: 1,
            tables: HashMap::new(),
            schema_lifecycle: Rc::new(()),
        })
    }

    fn provider_id(&self) -> &Id {
        &self.provider_id
    }

    fn check_session(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
    ) -> Result<(), MetadataError> {
        if !Rc::ptr_eq(&self.session, session) {
            return Err(MetadataError::ForeignSession);
        }
        if !std::ptr::eq(self.document, document) || document.revision() != self.workflow_revision {
            return Err(MetadataError::ForeignDocument);
        }
        Ok(())
    }

    fn check_table(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<(), MetadataError> {
        self.check_session(document, session)?;
        if !readable_table(document, table) {
            return Err(MetadataError::InvalidTable);
        }
        Ok(())
    }

    fn reserve(&mut self, count: u64) -> Result<u64, MetadataError> {
        let first = self.next_allocation;
        self.next_allocation = first
            .checked_add(count)
            .ok_or(MetadataError::IssuerExhausted)?;
        Ok(first)
    }

    /// Explicit, application-authorized metadata registration. Captions are
    /// display metadata and have no effect on IDs (even when duplicated).
    fn register_schema(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        specs: Vec<ColumnSpec>,
    ) -> Result<SchemaId, MetadataError> {
        self.check_table(document, session, table)?;
        if self.tables.contains_key(table) {
            return Err(MetadataError::SchemaAlreadyRegistered);
        }
        if self.tables.len() >= MAX_SCHEMAS {
            return Err(MetadataError::Capacity);
        }
        if !(1..=MAX_COLUMNS).contains(&specs.len()) || !specs.iter().all(ColumnSpec::valid) {
            return Err(MetadataError::InvalidColumns);
        }
        let first = self.reserve(2 + specs.len() as u64)?;
        let id = SchemaId::issued(&self.provider_id, first);
        let mut issued = (first + 2)..;
        let columns = specs
            .into_iter()
            .map(|spec| ColumnMetadata {
                id: ColumnId::issued(
                    &self.provider_id,
                    issued.next().expect("reserved column ID"),
                ),
                spec,
            })
            .collect();
        self.tables.insert(
            table.clone(),
            TableMetadata {
                id: id.clone(),
                revision: SchemaRevision::issued(&self.provider_id, first + 1),
                columns,
            },
        );
        self.schema_lifecycle = Rc::new(());
        Ok(id)
    }

    fn schema(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<&TableMetadata, MetadataError> {
        self.check_table(document, session, table)?;
        self.tables
            .get(table)
            .ok_or(MetadataError::SchemaUnavailable)
    }

    fn retire_schema(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<(), MetadataError> {
        self.check_table(document, session, table)?;
        self.tables
            .remove(table)
            .ok_or(MetadataError::SchemaUnavailable)?;
        self.schema_lifecycle = Rc::new(());
        Ok(())
    }
}

/// A receipt for one already-attached Sort schema and its current visit.
/// It is not proof by itself and cannot be constructed, cloned, or decoded.
pub struct SortSchemaLease {
    identity: Rc<()>,
    visit: Rc<()>,
    issuer: Id,
    table: Id,
    schema: SchemaId,
    revision: SchemaRevision,
}

/// Opaque capability owned by the trusted Define-Columns attachment, not by a
/// workflow file or the independently constructible NativeSchemaMetadata.
/// Construction stays private until an authorized host handoff is connected.
pub struct SortSchemaAuthority {
    issuer: AuthoringMetadataProvider,
    workflow: Id,
    visit: Rc<()>,
}

impl SortSchemaAuthority {
    fn current_schema<'a>(
        &'a self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        visit: &Rc<()>,
        table: &Id,
    ) -> Result<&'a TableMetadata, MetadataError> {
        if !Rc::ptr_eq(&self.visit, visit) {
            return Err(MetadataError::ForeignSession);
        }
        if document.id() != &self.workflow {
            return Err(MetadataError::ForeignDocument);
        }
        self.issuer.schema(document, session, table)
    }

    /// Pin the exact live schema. Stage and Apply must still reborrow; keeping
    /// this receipt does not keep the visit or the schema logically current.
    pub fn lease(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        visit: &Rc<()>,
        table: &Id,
    ) -> Result<SortSchemaLease, MetadataError> {
        let schema = self.current_schema(document, session, visit, table)?;
        Ok(SortSchemaLease {
            identity: Rc::new(()),
            visit: Rc::clone(visit),
            issuer: self.issuer.provider_id().clone(),
            table: table.clone(),
            schema: schema.id().clone(),
            revision: schema.revision().clone(),
        })
    }

    /// Lend only current authoring metadata: no row access, transferable
    /// permission, or reconstruction from a saved reference. The borrow
    /// prevents the issuer or document from changing while the proof lives.
    pub fn authenticated_schema<'a>(
        &'a self,
        document: &'a WorkflowDocument,
        session: &Rc<()>,
        visit: &Rc<()>,
        table: &'a Id,
        lease: &SortSchemaLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        let schema = self.current_schema(document, session, visit, table)?;
        if !Rc::ptr_eq(&lease.visit, visit)
            || &lease.issuer != self.issuer.provider_id()
            || &lease.table != table
            || &lease.schema != schema.id()
            || &lease.revision != schema.revision()
        {
            return Err(MetadataError::StaleSchema);
        }
        Ok(AuthenticatedSchema {
            document,
            table_id: table,
            provider_id: self.issuer.provider_id().as_str(),
            schema_id: schema.id().as_str(),
            schema_revision: schema.revision().as_str(),
            columns: Cow::Owned(
                schema
                    .columns()
                    .iter()
                    .map(|column| ColumnEvidence {
                        id: column.saved_id().into(),
                        caption: Some(&column.spec().caption),
                        kind: column.spec().kind,
                        nullable: column.spec().nullable,
                        available: column.spec().available,
                    })
                    .collect(),
            ),
        })
    }
}

#[derive(Default)]
pub(in crate::workflow) struct NativeSortDefineState {
    generation: Arc<()>,
    installed: Option<(u64, Weak<()>)>,
}

/// An explicit, one-use native Define request for this particular live draft.
/// It carries validated column configuration, not a provider or a proof.
pub struct NativeSortDefineRequest {
    generation: Arc<()>,
    document: *const WorkflowDocument,
    workflow: Id,
    revision: u64,
    session: Rc<()>,
    table: Id,
    columns: Vec<ColumnSpec>,
}

impl NativeSortDefineState {
    fn occupied_at(&self, document: &WorkflowDocument) -> bool {
        self.installed.as_ref().is_some_and(|(revision, lease)| {
            *revision == document.revision() && lease.upgrade().is_some()
        })
    }
}

impl WorkflowDraft {
    /// Stage the owning native host's explicit Define for one declared
    /// DataTable: a workflow Input, or a table that a step writes. No namespace, column ID, attachment or Sort visit is issued.
    pub fn stage_native_sort_define(
        &self,
        session: &Rc<()>,
        table: &Id,
        columns: Vec<ColumnSpec>,
    ) -> Result<NativeSortDefineRequest, MetadataError> {
        let document = self.editor.document();
        if !readable_table(document, table) {
            return Err(MetadataError::InvalidTable);
        }
        if self.native_sort_define.occupied_at(document) {
            return Err(MetadataError::SchemaAlreadyRegistered);
        }
        validate_schema_definition(&columns)?;
        Ok(NativeSortDefineRequest {
            generation: Arc::clone(&self.native_sort_define.generation),
            document,
            workflow: document.id().clone(),
            revision: document.revision(),
            session: Rc::clone(session),
            table: table.clone(),
            columns,
        })
    }

    /// Apply the same accepted native Define once. This is the only production
    /// construction path; descriptive NativeSchemaMetadata cannot enter it.
    /// The attachment receives the issuer that applied Define, never a new
    /// namespace, regenerated column IDs, or a serialized proof.
    pub fn apply_native_sort_define(
        &mut self,
        session: &Rc<()>,
        request: NativeSortDefineRequest,
    ) -> Result<(NativeSortSchemaAttachment, SchemaChangeOutcome), MetadataError> {
        let document = self.editor.document();
        if !Rc::ptr_eq(&request.session, session) {
            return Err(MetadataError::ForeignSession);
        }
        if !std::ptr::eq(request.document, document)
            || &request.workflow != document.id()
            || request.revision != document.revision()
        {
            return Err(MetadataError::ForeignDocument);
        }
        if !Arc::ptr_eq(&self.native_sort_define.generation, &request.generation) {
            return Err(MetadataError::StaleSchema);
        }
        if self.native_sort_define.occupied_at(document) {
            return Err(MetadataError::SchemaAlreadyRegistered);
        }
        if !readable_table(document, &request.table) {
            return Err(MetadataError::InvalidTable);
        }
        validate_schema_definition(&request.columns)?;

        let mut issuer = AuthoringMetadataProvider::new(document, Rc::clone(session))?;
        let change = issuer.stage_schema_change(
            document,
            session,
            &request.table,
            SchemaChange::Define(request.columns),
        )?;
        let outcome = issuer.apply_schema_change(document, session, change)?;

        let installation = Arc::new(());
        let revision = document.revision();
        let mut attachment = NativeSortSchemaAttachment::from_issuer(
            issuer,
            request.workflow,
            Some(request.table),
            Arc::clone(&installation),
        );
        attachment.settle(document);
        // Only an accepted real Define retires pending receipts or claims the
        // vacancy. The weak record does not keep a dropped attachment alive.
        self.native_sort_define = NativeSortDefineState {
            generation: Arc::new(()),
            installed: Some((revision, Arc::downgrade(&installation))),
        };
        Ok((attachment, outcome))
    }

    pub(in crate::workflow) fn has_native_sort_attachment(
        &self,
        attachment: &NativeSortSchemaAttachment,
    ) -> bool {
        let document = self.editor.document();
        self.native_sort_define
            .installed
            .as_ref()
            .is_some_and(|(revision, lease)| {
                *revision == document.revision()
                    && Weak::ptr_eq(lease, &Arc::downgrade(&attachment.installation))
            })
    }
}

impl NativeSortSchemaAttachment {
    // Only a successful, closed table transaction can carry unchanged input
    // definitions to its immediate successor. After Undo, replacement and
    // unrelated edits the host gives them again (`define_columns_again`), and
    // a cold Open has only what the steps name.
    fn finish_tabular_edit(&mut self, draft: &mut WorkflowDraft) {
        self.invalidate_sort_visits();
        let revision = draft.editor.document().revision();
        self.authority.issuer.workflow_revision = revision;
        self.settle(draft.editor.document());
        draft.native_sort_define.installed = Some((revision, Arc::downgrade(&self.installation)));
    }

    /// Current metadata for the same native Define-Columns UI, without any
    /// row values. Only the separate active consumer visit may borrow proof.
    pub fn schema(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<&TableMetadata, MetadataError> {
        if self
            .original
            .as_ref()
            .is_some_and(|original| original != table)
        {
            return Err(MetadataError::InvalidTable);
        }
        self.describe_schema(document, session, table)
    }

    /// Read descriptive schema metadata for any declared Input DataTable on
    /// this same issuer, not just the source admitted for Sort. No proof or
    /// visitor is created. An existing metadata-only session cannot be promoted
    /// to this attachment; the first trusted Define must occur on its live draft.
    pub fn describe_schema(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<&TableMetadata, MetadataError> {
        self.authority.issuer.schema(document, session, table)
    }

    /// Reuse the accepted issuer for real Replace/Undo/retire operations.
    /// Reject and no-op do not revoke the active consumer; a real change does.
    pub fn change_schema(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        change: SchemaChange,
    ) -> Result<SchemaChangeOutcome, MetadataError> {
        if self
            .original
            .as_ref()
            .is_some_and(|original| original != table)
        {
            return Err(MetadataError::InvalidTable);
        }
        self.change_described_schema(document, session, table, change)
    }

    /// Run the existing native schema transaction for a declared Input
    /// DataTable on the same issuer. This never changes the table allowed to
    /// lend a Sort proof. Conservatively retire the active Sort visit on any
    /// accepted semantic schema change, even on a sibling; refusal or no-op
    /// leaves the visit current.
    pub fn change_described_schema(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        change: SchemaChange,
    ) -> Result<SchemaChangeOutcome, MetadataError> {
        let issuer = &mut self.authority.issuer;
        let change = issuer.stage_schema_change(document, session, table, change)?;
        let outcome = issuer.apply_schema_change(document, session, change)?;
        if !matches!(outcome, SchemaChangeOutcome::Unchanged { .. }) {
            // From now on the user says which columns this table has.
            self.follows.remove(table);
            self.settle(document);
            self.invalidate_sort_visits();
        }
        Ok(outcome)
    }
}

/// Model data for a host's current authoring pane, not an execution/proof handle.
/// No provider constructor or capability is exposed, and nothing can be loaded
/// from workflow bytes. Only the private native Define Apply path uses this.
///
/// Descriptive Native Define metadata cannot act as the sealed Sort issuer:
/// ```compile_fail,E0599
/// use lensweft_editor::{Id, WorkflowDocument};
/// use lensweft_editor::workflow::column_identity::authoring_provider::NativeSchemaMetadata;
/// use std::rc::Rc;
///
/// fn cannot_promote(
///     metadata: &NativeSchemaMetadata,
///     document: &WorkflowDocument,
///     session: &Rc<()>,
///     table: &Id,
/// ) {
///     let _ = metadata.authenticated_schema(document, session, table);
/// }
/// ```
pub struct NativeSchemaMetadata(AuthoringMetadataProvider);

impl NativeSchemaMetadata {
    pub fn define(
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        columns: Vec<ColumnSpec>,
    ) -> Result<(Self, SchemaChangeOutcome), MetadataError> {
        if !readable_table(document, table) {
            return Err(MetadataError::InvalidTable);
        }
        validate_schema_definition(&columns)?;
        let mut metadata = Self(AuthoringMetadataProvider::new(
            document,
            Rc::clone(session),
        )?);
        let outcome = metadata.change(document, session, table, SchemaChange::Define(columns))?;
        Ok((metadata, outcome))
    }

    /// Borrow only current schema descriptions. This cannot lend a proof.
    pub fn schema(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
    ) -> Result<&TableMetadata, MetadataError> {
        self.0.schema(document, session, table)
    }

    pub fn change(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        change: SchemaChange,
    ) -> Result<SchemaChangeOutcome, MetadataError> {
        let staged = self
            .0
            .stage_schema_change(document, session, table, change)?;
        self.0.apply_schema_change(document, session, staged)
    }
}

#[cfg(test)]
mod native_metadata_tests {
    use super::*;
    use crate::{Scope, Variable};

    fn fixture(scope: Scope) -> WorkflowDocument {
        WorkflowDocument::with_variables(
            Id::new("define_columns_workflow").unwrap(),
            7,
            vec![],
            vec![Variable {
                id: Id::new("table").unwrap(),
                name: "Table".into(),
                ty: Scalar::DataTable,
                scope,
            }],
        )
        .unwrap()
    }

    fn column(caption: &str) -> ColumnSpec {
        ColumnSpec {
            caption: caption.into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        }
    }

    fn trusted_sort_authority(
        document: &WorkflowDocument,
        session: &Rc<()>,
        visit: &Rc<()>,
        table: &Id,
    ) -> (SortSchemaAuthority, SchemaRevision) {
        // Exercise the real private issuer and native schema transaction, not
        // a fabricated AuthenticatedSchema or public metadata upgrade.
        let mut issuer = AuthoringMetadataProvider::new(document, Rc::clone(session)).unwrap();
        let columns = vec![
            column("Same caption"),
            column("Same caption"),
            ColumnSpec {
                nullable: true,
                ..column("Nullable")
            },
            ColumnSpec {
                kind: Scalar::Boolean,
                ..column("Boolean")
            },
        ];
        let staged = issuer
            .stage_schema_change(document, session, table, SchemaChange::Define(columns))
            .unwrap();
        let SchemaChangeOutcome::Defined { revision, .. } = issuer
            .apply_schema_change(document, session, staged)
            .unwrap()
        else {
            panic!("must define the table on its own issuer");
        };
        (
            SortSchemaAuthority {
                issuer,
                workflow: document.id().clone(),
                visit: Rc::clone(visit),
            },
            revision,
        )
    }

    #[test]
    fn sort_authority_reborrows_only_live_exact_non_null_text_ids() {
        use super::super::{verify_sort_keys, ColumnIdentityError, SortDirection, SortKey};

        let document = fixture(Scope::Input);
        let same_wire = document.clone();
        let table = &document.variables()[0].id;
        let other_table = Id::new("wrong_table").unwrap();
        let session = Rc::new(());
        let visit = Rc::new(());
        let (authority, _) = trusted_sort_authority(&document, &session, &visit, table);
        let lease = authority.lease(&document, &session, &visit, table).unwrap();
        let keys = {
            let stage = authority
                .authenticated_schema(&document, &session, &visit, table, &lease)
                .unwrap();
            let choices = stage.text_column_choices().unwrap();
            assert_eq!(choices.len(), 2, "nullable and Boolean never offered");
            assert_eq!(choices[0].caption(), choices[1].caption());
            assert!(choices[0].reference() != choices[1].reference());
            let tagged = choices[1].reference().tagged_record();
            assert_eq!(tagged["type"], "Record");
            assert_eq!(tagged["value"].as_object().unwrap().len(), 5);
            assert_eq!(tagged["value"]["table_id"]["value"], table.as_str());
            let keys = [
                SortKey {
                    column: choices[1].reference().clone(),
                    direction: SortDirection::Desc,
                },
                SortKey {
                    column: choices[0].reference().clone(),
                    direction: SortDirection::Asc,
                },
            ];
            assert_eq!(
                verify_sort_keys(&document, table, Some(&stage), &keys),
                Ok(())
            );
            keys
        };
        assert_eq!(
            verify_sort_keys(&document, table, None, &keys),
            Err(ColumnIdentityError::ProviderUnavailable)
        );
        let apply = authority
            .authenticated_schema(&document, &session, &visit, table, &lease)
            .unwrap();
        assert_eq!(
            verify_sort_keys(&document, table, Some(&apply), &keys),
            Ok(())
        );
        assert_eq!(
            authority
                .authenticated_schema(&same_wire, &session, &visit, table, &lease)
                .err(),
            Some(MetadataError::ForeignDocument)
        );
        assert_eq!(
            authority
                .authenticated_schema(&document, &Rc::new(()), &visit, table, &lease)
                .err(),
            Some(MetadataError::ForeignSession)
        );
        assert_eq!(
            authority
                .authenticated_schema(&document, &session, &Rc::new(()), table, &lease)
                .err(),
            Some(MetadataError::ForeignSession)
        );
        assert_eq!(
            authority
                .authenticated_schema(&document, &session, &visit, &other_table, &lease)
                .err(),
            Some(MetadataError::InvalidTable)
        );
        let (other_issuer, _) = trusted_sort_authority(&document, &session, &visit, table);
        assert_eq!(
            other_issuer
                .authenticated_schema(&document, &session, &visit, table, &lease)
                .err(),
            Some(MetadataError::StaleSchema)
        );
    }

    #[test]
    fn sort_authority_stage_apply_uses_real_codec_and_one_undo() {
        use super::super::{SortDirection, SortKey};
        use crate::workflow::{
            decode,
            sort_binding::{
                build_sort_literal, parse_sort_binding, sort_authoring_fields,
                stage_sort_authoring, SortBindingIssue, SortInsertIssue, SortInsertion,
            },
            OpenedWorkflow, ReadOnlyReason, WorkflowDraft,
        };
        use crate::{Command, EditorSession, InsertionSlot};

        let table = Id::new("source_table").unwrap();
        let output = Id::new("writable_table").unwrap();
        let workflow = Id::new("sort_fixture").unwrap();
        let document = WorkflowDocument::with_variables(
            workflow.clone(),
            7,
            vec![],
            vec![
                Variable {
                    id: table.clone(),
                    name: "Same display".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Input,
                },
                Variable {
                    id: output.clone(),
                    name: "Same display".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Output,
                },
            ],
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Sort authoring only", EditorSession::new(document));
        let wire_before = draft.to_bytes().unwrap();
        let history_before = draft.editor().history_state();
        let session = Rc::new(());
        let visit = Rc::new(());
        let document = draft.editor().document();
        let (authority, _) = trusted_sort_authority(document, &session, &visit, &table);
        let lease = authority.lease(document, &session, &visit, &table).unwrap();
        let fields = sort_authoring_fields().unwrap();
        let literal = {
            let proof = authority
                .authenticated_schema(document, &session, &visit, &table, &lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            assert_eq!(choices.len(), 2);
            assert_eq!(choices[0].caption(), choices[1].caption());
            let keys = [
                SortKey {
                    column: choices[1].reference().clone(),
                    direction: SortDirection::Desc,
                },
                SortKey {
                    column: choices[0].reference().clone(),
                    direction: SortDirection::Asc,
                },
            ];
            let literal = build_sort_literal(document, &table, &proof, &keys).unwrap();
            let staged =
                stage_sort_authoring(fields, &literal, document, &table, &output, Some(&proof))
                    .unwrap();
            assert_eq!(staged.keys().len(), 2);
            assert!(staged.keys()[0].column == keys[0].column);
            assert!(staged.keys()[1].column == keys[1].column);
            assert_eq!(staged.source(), &table);
            assert_eq!(staged.destination(), &output);
            literal
        };
        let request = |revision| SortInsertion {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: (revision == 8).then(|| Id::new("sort_step").unwrap()),
            },
            node_id: Id::new(if revision == 7 {
                "sort_step"
            } else {
                "second_sort"
            })
            .unwrap(),
            fields,
            literal: &literal,
            source: &table,
            destination: &output,
        };
        assert_eq!(
            draft.insert_authenticated_sort(request(7), None, &session, &visit, &lease),
            Err(SortInsertIssue::Binding(SortBindingIssue::Provider(
                super::super::ColumnIdentityError::ProviderUnavailable
            )))
        );
        assert_eq!(
            draft.insert_authenticated_sort(
                request(7),
                Some(&authority),
                &session,
                &Rc::new(()),
                &lease,
            ),
            Err(SortInsertIssue::Authority(MetadataError::ForeignSession))
        );
        assert_eq!(draft.to_bytes().unwrap(), wire_before);
        assert_eq!(draft.editor().history_state(), history_before);
        assert_eq!(draft.editor().undo_depth(), 0);

        draft
            .insert_authenticated_sort(request(7), Some(&authority), &session, &visit, &lease)
            .unwrap();
        assert_eq!(draft.editor().document().revision(), 8);
        assert_eq!(draft.editor().undo_depth(), 1);
        let encoded = draft.to_bytes().unwrap();
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        let submitted: serde_json::Value = serde_json::from_str(&literal).unwrap();
        assert_eq!(json["body"][0]["action"], "data.sort");
        assert_eq!(json["body"][0]["version"], 1);
        assert_eq!(
            json["body"][0]["inputs"]["table"],
            serde_json::json!({"kind":"variable","id":"source_table"})
        );
        assert_eq!(json["body"][0]["inputs"]["columns"], submitted);
        assert_eq!(json["body"][0]["outputs"]["table"], "writable_table");
        let decoded_keys =
            parse_sort_binding(&json["body"][0]["inputs"]["columns"].to_string()).unwrap();
        assert_eq!(decoded_keys[0].direction, SortDirection::Desc);
        assert_eq!(decoded_keys[1].direction, SortDirection::Asc);
        assert!(decoded_keys[0].column != decoded_keys[1].column);

        let OpenedWorkflow::ReadOnly(cold) = decode(&encoded).unwrap() else {
            panic!("wire alone must not reopen as an authenticated Sort draft");
        };
        assert_eq!(
            cold.reason(),
            &ReadOnlyReason::UnsupportedV1("Sort requires live provider")
        );
        assert_eq!(cold.original_bytes(), encoded);

        // A live authored node is not transferable authoring authority. The
        // ordinary public document constructor must still reject this replay.
        assert_eq!(
            WorkflowDocument::with_variables(
                Id::new("separate_workflow").unwrap(),
                0,
                draft.editor().document().body().to_vec(),
                draft.editor().document().variables().to_vec(),
            )
            .err(),
            Some(crate::EditError::InvalidBinding)
        );

        let current_history = draft.editor().history_state();
        assert_eq!(
            draft.insert_authenticated_sort(request(8), Some(&authority), &session, &visit, &lease),
            Err(SortInsertIssue::Authority(MetadataError::ForeignDocument))
        );
        assert_eq!(draft.to_bytes().unwrap(), encoded);
        assert_eq!(draft.editor().history_state(), current_history);
        assert_eq!(draft.editor().undo_depth(), 1);

        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().revision(), 9);
        assert_eq!(draft.editor().history_state(), history_before);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.editor().document().body().is_empty());
    }

    #[test]
    fn sort_authority_rejects_old_lease_and_keys_on_replace_and_retire() {
        use super::super::{verify_sort_keys, ColumnIdentityError, SortDirection, SortKey};

        let document = fixture(Scope::Input);
        let table = &document.variables()[0].id;
        let session = Rc::new(());
        let visit = Rc::new(());
        let (mut authority, revision) = trusted_sort_authority(&document, &session, &visit, table);
        let lease = authority.lease(&document, &session, &visit, table).unwrap();
        let stale_key = {
            let proof = authority
                .authenticated_schema(&document, &session, &visit, table, &lease)
                .unwrap();
            SortKey {
                column: proof.text_column_choices().unwrap()[0].reference().clone(),
                direction: SortDirection::Asc,
            }
        };
        let id = authority
            .current_schema(&document, &session, &visit, table)
            .unwrap()
            .columns()[0]
            .id()
            .clone();
        let staged = authority
            .issuer
            .stage_schema_change(
                &document,
                &session,
                table,
                SchemaChange::Replace {
                    expected: revision,
                    columns: vec![ColumnChange::Keep {
                        id,
                        spec: column("Renamed"),
                    }],
                },
            )
            .unwrap();
        let SchemaChangeOutcome::Changed { revision, .. } = authority
            .issuer
            .apply_schema_change(&document, &session, staged)
            .unwrap()
        else {
            panic!("schema change must advance revision");
        };
        assert_eq!(
            authority
                .authenticated_schema(&document, &session, &visit, table, &lease)
                .err(),
            Some(MetadataError::StaleSchema)
        );
        let new_lease = authority.lease(&document, &session, &visit, table).unwrap();
        {
            let fresh = authority
                .authenticated_schema(&document, &session, &visit, table, &new_lease)
                .unwrap();
            assert_eq!(
                verify_sort_keys(&document, table, Some(&fresh), &[stale_key]),
                Err(ColumnIdentityError::StaleSchema)
            );
            assert_eq!(fresh.text_column_choices().unwrap()[0].caption(), "Renamed");
        }
        let retire = authority
            .issuer
            .stage_schema_change(
                &document,
                &session,
                table,
                SchemaChange::Retire { expected: revision },
            )
            .unwrap();
        authority
            .issuer
            .apply_schema_change(&document, &session, retire)
            .unwrap();
        assert_eq!(
            authority
                .authenticated_schema(&document, &session, &visit, table, &new_lease)
                .err(),
            Some(MetadataError::SchemaUnavailable)
        );
    }

    #[test]
    fn native_schema_metadata_requires_exact_document_and_input_session() {
        let document = fixture(Scope::Input);
        let other_document = fixture(Scope::Input);
        let output_document = fixture(Scope::Output);
        let table = &document.variables()[0].id;
        let session = Rc::new(());
        let (metadata, _) =
            NativeSchemaMetadata::define(&document, &session, table, vec![column("Title")])
                .unwrap();

        assert_eq!(
            metadata.schema(&other_document, &session, table).err(),
            Some(MetadataError::ForeignDocument),
        );
        assert_eq!(
            metadata.schema(&document, &Rc::new(()), table).err(),
            Some(MetadataError::ForeignSession),
        );
        assert_eq!(
            NativeSchemaMetadata::define(&output_document, &session, table, vec![column("Title")])
                .err(),
            Some(MetadataError::InvalidTable),
        );
        let current = metadata.schema(&document, &session, table).unwrap();
        assert_eq!(current.columns()[0].spec().caption, "Title");
        assert_eq!(document.revision(), 7);
    }

    #[test]
    fn native_schema_staged_vacancy_cannot_survive_define_retire() {
        let document = fixture(Scope::Input);
        let table = &document.variables()[0].id;
        let session = Rc::new(());
        let mut issuer = AuthoringMetadataProvider::new(&document, Rc::clone(&session)).unwrap();
        let stale = issuer
            .stage_schema_change(
                &document,
                &session,
                table,
                SchemaChange::Define(vec![column("Old")]),
            )
            .unwrap();
        let current = issuer
            .stage_schema_change(
                &document,
                &session,
                table,
                SchemaChange::Define(vec![column("New")]),
            )
            .unwrap();
        let SchemaChangeOutcome::Defined { revision, .. } = issuer
            .apply_schema_change(&document, &session, current)
            .unwrap()
        else {
            panic!("expected Define");
        };
        let current = issuer
            .stage_schema_change(
                &document,
                &session,
                table,
                SchemaChange::Retire { expected: revision },
            )
            .unwrap();
        assert!(matches!(
            issuer
                .apply_schema_change(&document, &session, current)
                .unwrap(),
            SchemaChangeOutcome::Retired { .. },
        ));
        assert_eq!(
            issuer.apply_schema_change(&document, &session, stale).err(),
            Some(MetadataError::StaleSchema),
        );
        assert_eq!(
            issuer.schema(&document, &session, table).err(),
            Some(MetadataError::SchemaUnavailable),
        );
        assert_eq!(document.revision(), 7);
    }
}
