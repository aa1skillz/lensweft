use super::{
    AuthoringMetadataProvider, ColumnId, ColumnMetadata, ColumnSpec, MetadataError, SchemaId,
    SchemaRevision, TableMetadata, MAX_COLUMNS, MAX_SCHEMAS,
};
use crate::{Id, Scalar, WorkflowDocument};
use std::{collections::HashSet, ptr, rc::Rc};

/// Explicitly supported primitive metadata types for the initial app-owned
/// authoring surface. Legacy trusted imports are not broadened or reclassified.
pub const MAX_SESSION_SCHEMA_COLUMNS: usize = MAX_COLUMNS;

pub const SESSION_SCHEMA_COLUMN_KINDS: [Scalar; 3] = [Scalar::Text, Scalar::Boolean, Scalar::Date];

/// Existing columns retain exactly their issued ID. An omitted old column
/// is retired. An anonymous New receives its identity only on successful Apply.
pub enum ColumnChange {
    Keep { id: ColumnId, spec: ColumnSpec },
    New(ColumnSpec),
}

pub enum SchemaChange {
    Define(Vec<ColumnSpec>),
    Replace {
        expected: SchemaRevision,
        columns: Vec<ColumnChange>,
    },
    Retire {
        expected: SchemaRevision,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum SchemaChangeOutcome {
    Defined {
        schema: SchemaId,
        revision: SchemaRevision,
    },
    Changed {
        schema: SchemaId,
        revision: SchemaRevision,
    },
    Unchanged {
        schema: SchemaId,
        revision: SchemaRevision,
    },
    /// Identifies the last live revision. There is no proof for it after retire.
    Retired {
        schema: SchemaId,
        revision: SchemaRevision,
    },
}

#[must_use = "dropping the staged change cancels it"]
pub(super) struct StagedSchemaChange {
    issuer: Id,
    session: Rc<()>,
    // A borrowed document cannot be stored by a native form across frames.
    // The opaque address is only compared, never dereferenced. The trusted
    // session and exact monotonically checked draft revision also must match.
    document: *const WorkflowDocument,
    workflow_revision: u64,
    table: Id,
    prior: PriorSchema,
    change: SchemaChange,
}

enum PriorSchema {
    // Global registration marker, not a row snapshot or a schema revision.
    // Holding the old token prevents absence/delete/recreate ABA, and bounds
    // memory without a per-variable tombstone map. Other registrations may
    // conservatively invalidate an absent draft.
    Absent(Rc<()>),
    Present {
        id: SchemaId,
        revision: SchemaRevision,
    },
}

impl ColumnChange {
    fn spec(&self) -> &ColumnSpec {
        match self {
            Self::Keep { spec, .. } | Self::New(spec) => spec,
        }
    }
}

fn valid_session_spec(spec: &ColumnSpec) -> bool {
    spec.valid()
        && !spec.caption.trim().is_empty()
        && spec.available
        && SESSION_SCHEMA_COLUMN_KINDS.contains(&spec.kind)
}

fn check_specs<'a>(
    specs: impl ExactSizeIterator<Item = &'a ColumnSpec>,
) -> Result<(), MetadataError> {
    if !(1..=MAX_COLUMNS).contains(&specs.len()) || !specs.into_iter().all(valid_session_spec) {
        return Err(MetadataError::InvalidColumns);
    }
    Ok(())
}

/// Pure preflight for a host which must not allocate its first namespace
/// until staged column metadata is valid. This cannot validate scope or mint.
pub fn validate_schema_definition(columns: &[ColumnSpec]) -> Result<(), MetadataError> {
    check_specs(columns.iter())
}

impl AuthoringMetadataProvider {
    pub(super) fn stage_schema_change(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        table: &Id,
        change: SchemaChange,
    ) -> Result<StagedSchemaChange, MetadataError> {
        use MetadataError as E;
        self.check_table(document, session, table)?;
        let prior = match &change {
            SchemaChange::Define(columns) => {
                if self.tables.contains_key(table) {
                    return Err(E::SchemaAlreadyRegistered);
                }
                if self.tables.len() >= MAX_SCHEMAS {
                    return Err(E::Capacity);
                }
                validate_schema_definition(columns)?;
                PriorSchema::Absent(Rc::clone(&self.schema_lifecycle))
            }
            SchemaChange::Replace { expected, columns } => {
                let current = self.session_schema_at(table, expected)?;
                check_specs(columns.iter().map(ColumnChange::spec))?;
                let mut used = HashSet::new();
                for column in columns {
                    if let ColumnChange::Keep { id, .. } = column {
                        if !used.insert(id) {
                            return Err(E::InvalidOrder);
                        }
                        if !current.columns().iter().any(|live| live.id() == id) {
                            return Err(E::ColumnUnavailable);
                        }
                    }
                }
                PriorSchema::Present {
                    id: current.id().clone(),
                    revision: expected.clone(),
                }
            }
            SchemaChange::Retire { expected } => {
                let current = self.session_schema_at(table, expected)?;
                PriorSchema::Present {
                    id: current.id().clone(),
                    revision: expected.clone(),
                }
            }
        };
        Ok(StagedSchemaChange {
            issuer: self.provider_id().clone(),
            session: Rc::clone(session),
            document,
            workflow_revision: document.revision(),
            table: table.clone(),
            prior,
            change,
        })
    }

    fn session_schema_at(
        &self,
        table: &Id,
        expected: &SchemaRevision,
    ) -> Result<&TableMetadata, MetadataError> {
        use MetadataError as E;
        let current = self.tables.get(table).ok_or(E::SchemaUnavailable)?;
        if current.revision() != expected {
            return Err(E::StaleSchema);
        }
        Ok(current)
    }

    /// Commit with one mutation boundary. The plan cannot be retargeted,
    /// serialized, cloned or replayed. No workflow/Undo or row mutation here.
    pub(super) fn apply_schema_change(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        staged: StagedSchemaChange,
    ) -> Result<SchemaChangeOutcome, MetadataError> {
        use MetadataError as E;
        use SchemaChangeOutcome as Outcome;

        self.check_table(document, session, &staged.table)?;
        if &staged.issuer != self.provider_id() || !Rc::ptr_eq(&staged.session, session) {
            return Err(E::ForeignSession);
        }
        if !ptr::eq(staged.document, document) || staged.workflow_revision != document.revision() {
            return Err(E::ForeignDocument);
        }
        let table = &staged.table;
        match &staged.prior {
            PriorSchema::Absent(epoch)
                if Rc::ptr_eq(epoch, &self.schema_lifecycle)
                    && !self.tables.contains_key(table) => {}
            PriorSchema::Present { id, revision }
                if self.tables.get(table).is_some_and(|current| {
                    current.id() == id && current.revision() == revision
                }) => {}
            _ => return Err(E::StaleSchema),
        }

        match staged.change {
            SchemaChange::Define(columns) => {
                let schema = self.register_schema(document, session, table, columns)?;
                let revision = self.tables[table].revision().clone();
                Ok(Outcome::Defined { schema, revision })
            }
            SchemaChange::Replace { expected, columns } => {
                self.replace_session_columns(table, expected, columns)
            }
            SchemaChange::Retire { expected } => {
                let schema = self.session_schema_at(table, &expected)?.id().clone();
                self.retire_schema(document, session, table)?;
                Ok(Outcome::Retired {
                    schema,
                    revision: expected,
                })
            }
        }
    }

    pub(super) fn replace_session_columns(
        &mut self,
        table: &Id,
        expected: SchemaRevision,
        columns: Vec<ColumnChange>,
    ) -> Result<SchemaChangeOutcome, MetadataError> {
        use SchemaChangeOutcome as Outcome;

        let current = self.session_schema_at(table, &expected)?;
        let schema = current.id().clone();
        if current.columns().len() == columns.len()
            && current.columns().iter().zip(&columns).all(|(live, proposed)| {
                matches!(proposed, ColumnChange::Keep { id, spec } if live.id() == id && live.spec() == spec)
            })
        {
            return Ok(Outcome::Unchanged { schema, revision: expected });
        }

        // Each real Apply has one new revision, regardless of the number of
        // renames/reorders/removals/adds. Reserve up front; no fallible metadata
        // operation follows. Omitted IDs cannot occur in a later live Keep.
        let fresh = columns
            .iter()
            .filter(|change| matches!(change, ColumnChange::New(_)))
            .count();
        let serial = self.reserve(1 + fresh as u64)?;
        let revision = SchemaRevision::issued(self.provider_id(), serial);
        let mut new_columns = (serial + 1)..;
        let columns = columns
            .into_iter()
            .map(|column| match column {
                ColumnChange::Keep { id, spec } => ColumnMetadata { id, spec },
                ColumnChange::New(spec) => ColumnMetadata {
                    id: ColumnId::issued(
                        self.provider_id(),
                        new_columns.next().expect("reserved column ID"),
                    ),
                    spec,
                },
            })
            .collect();
        let current = self.tables.get_mut(table).expect("prechecked live schema");
        current.columns = columns;
        current.revision = revision.clone();
        Ok(Outcome::Changed { schema, revision })
    }
}
