//! Metadata-only native schema transactions. No proof, data or Runtime capability.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Id, Scalar, Scope, WorkflowDocument};

use super::declared_table;
mod schema_change;
pub use schema_change::{
    validate_schema_definition, ColumnChange, SchemaChange, SchemaChangeOutcome,
    MAX_SESSION_SCHEMA_COLUMNS, SESSION_SCHEMA_COLUMN_KINDS,
};

const MAX_SCHEMAS: usize = 256;
const MAX_COLUMNS: usize = 512;
const MAX_CAPTION_BYTES: usize = 512;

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
}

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
        let serial = NEXT_NAMESPACE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| MetadataError::IssuerExhausted)?;
        let provider_id = Id::new(&format!("studio_variables_schema_{serial}"))
            .map_err(|_| MetadataError::InvalidIdentity)?;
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
        if !declared_table(document, table, |scope| scope == Scope::Input) {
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

/// Model data for a host's current authoring pane, not an execution/proof handle.
/// No provider constructor or capability is exposed, and nothing can be loaded
/// from workflow bytes. Only the private native Define Apply path uses this.
pub struct NativeSchemaMetadata(AuthoringMetadataProvider);

impl NativeSchemaMetadata {
    pub fn define(
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        columns: Vec<ColumnSpec>,
    ) -> Result<(Self, SchemaChangeOutcome), MetadataError> {
        if !declared_table(document, table, |scope| scope == Scope::Input) {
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
    use crate::Variable;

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
