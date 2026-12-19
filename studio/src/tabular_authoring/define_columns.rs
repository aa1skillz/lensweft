//! Native application-owned Define Columns for the exact live draft session.
//! No workflow bytes, preview, external lease, or user-supplied ID can create
//! or edit this publisher. The only input is an explicit column definition.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::Context;
use lensweft_editor::workflow::column_identity::authoring_provider::{
    ColumnChange, ColumnId, ColumnSpec, MetadataError, NativeSchemaMetadata, SchemaChange,
    SchemaChangeOutcome, SchemaRevision, validate_schema_definition,
};
use lensweft_editor::{Id, Scalar, Scope};

use super::{AttachedTabularMetadata, DraftPin, Studio};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DefineColumnsError {
    Busy,
    StaleDraft,
    UnsupportedSource,
    NoUndo,
    Provider(MetadataError),
}

enum SourcePin {
    Fresh(Option<Rc<()>>),
    Native(Rc<()>),
}

impl SourcePin {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Fresh(None), Self::Fresh(None)) => true,
            (Self::Fresh(Some(a)), Self::Fresh(Some(b))) | (Self::Native(a), Self::Native(b)) => {
                Rc::ptr_eq(a, b)
            }
            _ => false,
        }
    }
}

/// Exact modal-capture target. Its fields are private, and it confers no
/// authority on a new document, revision, attachment, table or schema.
pub struct DefineColumnsRequest {
    draft: DraftPin,
    visit: Rc<()>,
    table: Id,
    source: SourcePin,
    schema: Option<SchemaRevision>,
}

type Columns = Vec<(ColumnId, ColumnSpec)>;

pub struct DefineColumnsSeed {
    pub request: DefineColumnsRequest,
    pub revision: Option<SchemaRevision>,
    pub columns: Columns,
    pub can_undo: bool,
}

#[derive(Default)]
pub(super) struct NativeDefinitions {
    last: Option<SchemaUndo>,
}

struct SchemaUndo {
    table: Id,
    applied: SchemaRevision,
    previous: Option<Columns>,
}

impl Studio {
    /// Capture existing app-owned metadata, or a vacant definition. Opening
    /// and declining the panel does not reserve an issuer or any identifiers.
    pub(in crate::studio) fn begin_define_columns(
        &self,
        table: &Id,
    ) -> Result<DefineColumnsSeed, DefineColumnsError> {
        use DefineColumnsError as E;
        // The Variables modal itself is the deliberate owner of this edit.
        if self.file_busy
            || self.open_file_request.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.test_panel.is_some()
            || self.binding_lens.is_some()
        {
            return Err(E::Busy);
        }
        let visit = self.define_columns_visit().ok_or(E::StaleDraft)?;
        let draft = DraftPin::current(self).ok_or(E::StaleDraft)?;
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        let mut matching = document.variables().iter().filter(|var| &var.id == table);
        if !matching
            .next()
            .is_some_and(|var| var.scope == Scope::Input && var.ty == Scalar::DataTable)
            || matching.next().is_some()
        {
            return Err(E::UnsupportedSource);
        }

        let (source, revision, columns, can_undo) = match self.tabular_metadata.as_ref() {
            Some(attached) if attached.pin.matches(self) => {
                let native = &attached.native_definitions;
                let issuer = &attached.metadata;
                let schema = match issuer.schema(document, &self.document_session, table) {
                    Ok(schema) => Some(schema),
                    Err(MetadataError::SchemaUnavailable) => None,
                    Err(issue) => return Err(E::Provider(issue)),
                };
                let revision = schema.map(|schema| schema.revision().clone());
                let columns = schema
                    .map(|schema| {
                        schema
                            .columns()
                            .iter()
                            .map(|column| (column.id().clone(), column.spec().clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                let can_undo = native.last.as_ref().is_some_and(|entry| {
                    &entry.table == table && revision.as_ref() == Some(&entry.applied)
                });
                (
                    SourcePin::Native(Rc::clone(&attached.lease)),
                    revision,
                    columns,
                    can_undo,
                )
            }
            // Do not revive a provider from an older workflow revision.
            // Explicit fresh Apply may replace a stale attachment only if it
            // is the exact one observed when opening this current draft.
            Some(stale) => (
                SourcePin::Fresh(Some(Rc::clone(&stale.lease))),
                None,
                Vec::new(),
                false,
            ),
            None => (SourcePin::Fresh(None), None, Vec::new(), false),
        };

        Ok(DefineColumnsSeed {
            request: DefineColumnsRequest {
                draft,
                visit,
                table: table.clone(),
                source,
                schema: revision.clone(),
            },
            revision,
            columns,
            can_undo,
        })
    }

    fn recheck_define_columns(
        &self,
        request: &DefineColumnsRequest,
    ) -> Result<DefineColumnsSeed, DefineColumnsError> {
        use DefineColumnsError as E;
        if !request.draft.matches(self) || !self.define_columns_request_is_current(request) {
            return Err(E::StaleDraft);
        }
        let current = self.begin_define_columns(&request.table)?;
        if !Rc::ptr_eq(&request.visit, &current.request.visit)
            || !request.source.matches(&current.request.source)
            || request.schema != current.request.schema
        {
            return Err(E::StaleDraft);
        }
        Ok(current)
    }

    /// Apply exactly the explicitly staged Define or Replace in one provider
    /// transaction. No workflow edit, save, data access or execution occurs.
    pub(in crate::studio) fn apply_define_columns(
        &mut self,
        request: &DefineColumnsRequest,
        change: SchemaChange,
        cx: &mut Context<Self>,
    ) -> Result<(), DefineColumnsError> {
        use DefineColumnsError as E;
        let current = self.recheck_define_columns(request)?;
        match (&current.revision, &change) {
            (None, SchemaChange::Define(specs)) => {
                // No namespace may be reserved by malformed input.
                validate_schema_definition(specs).map_err(E::Provider)?;
            }
            (Some(revision), SchemaChange::Replace { expected, .. }) if revision == expected => {}
            // Retirement is an internal Undo operation, not an Apply mode.
            _ => return Err(E::StaleDraft),
        }
        let previous = current.revision.map(|_| current.columns);
        let native = matches!(&request.source, SourcePin::Native(_));
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        let session = &self.document_session;
        if native {
            let active = self.tabular_metadata.as_mut().ok_or(E::StaleDraft)?;
            let history = &mut active.native_definitions;
            match active
                .metadata
                .change(document, session, &request.table, change)
                .map_err(E::Provider)?
            {
                SchemaChangeOutcome::Defined { revision, .. }
                | SchemaChangeOutcome::Changed { revision, .. } => {
                    history.last = Some(SchemaUndo {
                        table: request.table.clone(),
                        applied: revision,
                        previous,
                    });
                }
                SchemaChangeOutcome::Unchanged { .. } => return Ok(()),
                SchemaChangeOutcome::Retired { .. } => {
                    unreachable!("Apply does not request retirement")
                }
            }
        } else {
            let SchemaChange::Define(columns) = change else {
                return Err(E::StaleDraft);
            };
            let (metadata, outcome) =
                NativeSchemaMetadata::define(document, session, &request.table, columns)
                    .map_err(E::Provider)?;
            let SchemaChangeOutcome::Defined { revision, .. } = outcome else {
                unreachable!("first Apply must define a new schema");
            };
            self.tabular_metadata = Some(AttachedTabularMetadata {
                pin: current.request.draft,
                lease: Rc::new(()),
                metadata,
                native_definitions: NativeDefinitions {
                    last: Some(SchemaUndo {
                        table: request.table.clone(),
                        applied: revision,
                        previous: None,
                    }),
                },
            });
        }
        cx.notify();
        Ok(())
    }

    /// Undo the most recent schema edit for this current table/session.
    /// Restore column definitions, not provider state: a deleted identity never
    /// comes back and a restored schema structure has a fresh revision.
    pub(in crate::studio) fn undo_define_columns(
        &mut self,
        request: &DefineColumnsRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), DefineColumnsError> {
        use DefineColumnsError as E;
        let current = self.recheck_define_columns(request)?;
        if !current.can_undo {
            return Err(E::NoUndo);
        }
        let document = self.document.editable().ok_or(E::StaleDraft)?.document();
        let active = self.tabular_metadata.as_mut().ok_or(E::StaleDraft)?;
        let history = &mut active.native_definitions;
        let previous = history.last.as_ref().ok_or(E::NoUndo)?;
        let expected = previous.applied.clone();
        let change = match &previous.previous {
            None => SchemaChange::Retire { expected },
            Some(previous) => {
                let live = current
                    .columns
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect::<HashSet<_>>();
                let columns = previous
                    .iter()
                    .map(|(id, spec)| {
                        if live.contains(id) {
                            ColumnChange::Keep {
                                id: id.clone(),
                                spec: spec.clone(),
                            }
                        } else {
                            ColumnChange::New(spec.clone())
                        }
                    })
                    .collect();
                SchemaChange::Replace { expected, columns }
            }
        };
        active
            .metadata
            .change(document, &self.document_session, &request.table, change)
            .map_err(E::Provider)?;
        history.last = None;
        cx.notify();
        Ok(())
    }
}
