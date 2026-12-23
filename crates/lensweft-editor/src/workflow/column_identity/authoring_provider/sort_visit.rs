//! Visits borrow one already-installed Sort issuer. Open, close, and revocation
//! do not issue a schema, change workflow bytes, or keep proof alive.

use std::{
    collections::HashSet,
    rc::{Rc, Weak},
    sync::{Arc, Weak as InstallationWeak},
};

use super::{
    AuthenticatedSchema, AuthoringMetadataProvider, MetadataError, SortSchemaAuthority,
    SortSchemaLease,
};
use crate::workflow::{
    column_identity::produced_table,
    sort_binding::{SortInsertIssue, SortInsertion},
    WorkflowDraft,
};
use crate::{Id, WorkflowDocument};
mod saved;
pub use saved::{SortControlIssue, SortSavedStage, StagedSavedSort};

/// The opaque owner of an installed issuer. Only the trusted publisher in the
/// parent module may construct it. Metadata projections are not a constructor.
pub struct NativeSortSchemaAttachment {
    pub(super) authority: SortSchemaAuthority,
    pub(super) table: Id,
    /// Result tables whose columns follow from a saved table step.
    pub(super) derived: HashSet<Id>,
    /// Tables whose columns were taken from the names in saved steps.
    pub(super) recalled: HashSet<Id>,
    /// Tables that can have more columns than the ones known here.
    pub(super) partial: HashSet<Id>,
    /// Tables with columns that only the steps of the workflow tell.
    pub(super) told: HashSet<Id>,
    /// The step whose names come first, and whether others were left out.
    pub(super) edited: Option<Id>,
    pub(super) cut: bool,
    /// No definition of the user was there first.
    pub(super) from_recall: bool,
    pub(super) installation: Arc<()>,
    live_visit: Weak<()>,
    pub(super) predicate_visit: Weak<()>,
    pub(super) join_visit: Weak<()>,
}

/// One live Sort consumer visit. A lease contains no ownership of this marker.
/// Dropping this non-clone handle retires the visit even if its lease survives.
pub struct SortConsumerVisit {
    live: Rc<()>,
    installation: InstallationWeak<()>,
}

impl NativeSortSchemaAttachment {
    // Called only after an authoritative Define transaction has succeeded.
    // The internal sentinel is not an active consumer visit.
    pub(super) fn from_issuer(
        issuer: AuthoringMetadataProvider,
        workflow: Id,
        table: Id,
        installation: Arc<()>,
    ) -> Self {
        Self {
            authority: SortSchemaAuthority {
                issuer,
                workflow,
                visit: Rc::new(()),
            },
            table,
            derived: HashSet::new(),
            recalled: HashSet::new(),
            partial: HashSet::new(),
            told: HashSet::new(),
            edited: None,
            cut: false,
            from_recall: false,
            installation,
            live_visit: Weak::new(),
            predicate_visit: Weak::new(),
            join_visit: Weak::new(),
        }
    }

    /// A fresh, explicit visit on the same installed issuer. A refused open
    /// leaves the existing visit live; a successful open retires it.
    pub fn begin_sort_visit(
        &mut self,
        document: &WorkflowDocument,
        session: &Rc<()>,
    ) -> Result<SortConsumerVisit, MetadataError> {
        let issuer = &self.authority.issuer;
        // A result table can still lend proof after the original is retired.
        if let Err(error) = issuer.schema(document, session, &self.table) {
            if error != MetadataError::SchemaUnavailable || issuer.tables.is_empty() {
                return Err(error);
            }
        }
        if document.id() != &self.authority.workflow {
            return Err(MetadataError::ForeignDocument);
        }
        // Keep the lease's issuer token distinct from visit liveness. The
        // authority and the lease both hold the former, never the latter.
        self.invalidate_sort_visits();
        let live = Rc::new(());
        self.live_visit = Rc::downgrade(&live);
        Ok(SortConsumerVisit {
            live,
            installation: Arc::downgrade(&self.installation),
        })
    }

    fn require_visit(&self, visit: &SortConsumerVisit) -> Result<(), MetadataError> {
        if visit
            .installation
            .ptr_eq(&Arc::downgrade(&self.installation))
            && self.live_visit.ptr_eq(&Rc::downgrade(&visit.live))
        {
            Ok(())
        } else {
            Err(MetadataError::ForeignSession)
        }
    }

    // Among the workflow Inputs only the original definition lends a Sort
    // proof. A table that a step writes has no such original to protect, and
    // neither has an Input whose columns were taken from its own saved steps.
    // Where the saved steps came first, there is no original at all.
    fn require_table(&self, document: &WorkflowDocument, table: &Id) -> Result<(), MetadataError> {
        if self.from_recall
            || table == &self.table
            || self.recalled.contains(table)
            || produced_table(document, table)
        {
            Ok(())
        } else {
            Err(MetadataError::InvalidTable)
        }
    }

    /// Capture a non-clone receipt for a directed, declared Input table and
    /// its current schema on this visit. This is not an authoring proof.
    pub fn sort_lease(
        &self,
        document: &WorkflowDocument,
        session: &Rc<()>,
        visit: &SortConsumerVisit,
        table: &Id,
    ) -> Result<SortSchemaLease, MetadataError> {
        self.require_visit(visit)?;
        self.require_table(document, table)?;
        self.authority
            .lease(document, session, &self.authority.visit, table)
    }

    /// Lend proof synchronously for Stage only. The Rust borrow keeps the
    /// visit, receipt, document, and installed issuer live during this call.
    pub fn authenticated_schema<'a>(
        &'a self,
        document: &'a WorkflowDocument,
        session: &Rc<()>,
        visit: &'a SortConsumerVisit,
        table: &'a Id,
        lease: &'a SortSchemaLease,
    ) -> Result<AuthenticatedSchema<'a>, MetadataError> {
        self.require_visit(visit)?;
        self.require_table(document, table)?;
        self.authority
            .authenticated_schema(document, session, &self.authority.visit, table, lease)
    }

    /// Recheck the live visit at the actual Editor insertion boundary. The
    /// Editor reborrows proof and checks the whole wire before mutating. A
    /// refusal leaves the visit usable; a commit retires this visit and keeps
    /// the unchanged input schemas available for a fresh Properties visit.
    pub fn apply_sort(
        &mut self,
        draft: &mut WorkflowDraft,
        request: SortInsertion<'_>,
        session: &Rc<()>,
        visit: &SortConsumerVisit,
        lease: &SortSchemaLease,
    ) -> Result<(), SortInsertIssue> {
        self.require_visit(visit)
            .map_err(SortInsertIssue::Authority)?;
        self.require_table(draft.editor.document(), request.source)
            .map_err(SortInsertIssue::Authority)?;
        if !draft.has_native_sort_attachment(self) {
            return Err(SortInsertIssue::Authority(MetadataError::ForeignDocument));
        }
        draft.insert_authenticated_sort(
            request,
            Some(&self.authority),
            session,
            &self.authority.visit,
            lease,
        )?;
        self.finish_tabular_edit(draft);
        Ok(())
    }

    /// Explicit cancel/close. A late close cannot revoke a later visitor.
    pub fn revoke_sort_visit(&mut self, visit: &SortConsumerVisit) -> bool {
        if self.require_visit(visit).is_err() {
            return false;
        }
        self.invalidate_sort_visits();
        true
    }

    /// The trusted schema owner invokes this after a real accepted
    /// change/Undo/retirement; it may also explicitly tear down an attachment.
    /// A refusal or semantic schema no-op should not call it.
    pub fn invalidate_sort_visits(&mut self) {
        self.live_visit = Weak::new();
        self.predicate_visit = Weak::new();
        self.join_visit = Weak::new();
        self.authority.visit = Rc::new(());
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ColumnChange, ColumnSpec, SchemaChange};
    use super::*;
    use crate::workflow::column_identity::{SortDirection, SortKey};
    use crate::workflow::sort_binding::{
        build_sort_literal, sort_authoring_fields, stage_sort_authoring, SortBindingIssue,
    };
    use crate::{Command, EditorSession, InsertionSlot, Scalar, Scope, Variable};

    fn id(s: &str) -> Id {
        Id::new(s).unwrap()
    }

    fn model(source: &Id, target: &Id) -> WorkflowDocument {
        WorkflowDocument::with_variables(
            id("consumer_visit_draft"),
            7,
            vec![],
            [(source, Scope::Input), (target, Scope::Output)]
                .into_iter()
                .map(|(id, scope)| Variable {
                    id: id.clone(),
                    name: "Same display".into(),
                    ty: Scalar::DataTable,
                    scope,
                })
                .collect(),
        )
        .unwrap()
    }

    fn columns() -> Vec<ColumnSpec> {
        vec![
            ColumnSpec {
                caption: "Identical heading".into(),
                kind: Scalar::Text,
                nullable: false,
                available: true,
            };
            2
        ]
    }

    fn initial_provider(
        document: &WorkflowDocument,
        session: &Rc<()>,
        source: &Id,
    ) -> NativeSortSchemaAttachment {
        // Exercise the actual issuer and stage/apply transaction. This fixture
        // is private and does not expose a production installation shortcut.
        let mut issuer = AuthoringMetadataProvider::new(document, Rc::clone(session)).unwrap();
        let change = issuer
            .stage_schema_change(document, session, source, SchemaChange::Define(columns()))
            .unwrap();
        issuer
            .apply_schema_change(document, session, change)
            .unwrap();
        NativeSortSchemaAttachment::from_issuer(
            issuer,
            document.id().clone(),
            source.clone(),
            Arc::new(()),
        )
    }

    #[test]
    fn sort_visits_reuse_schema_and_ids_but_never_old_receipts() {
        let source = id("source");
        let target = id("target");
        let doc = model(&source, &target);
        let session = Rc::new(());
        let mut attachment = initial_provider(&doc, &session, &source);
        let first = attachment.begin_sort_visit(&doc, &session).unwrap();
        let first_lease = attachment
            .sort_lease(&doc, &session, &first, &source)
            .unwrap();
        let expected = {
            let proof = attachment
                .authenticated_schema(&doc, &session, &first, &source, &first_lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            assert_eq!(choices.len(), 2);
            assert_eq!(choices[0].caption(), choices[1].caption());
            assert!(choices[0].reference() != choices[1].reference());
            choices
                .into_iter()
                .map(|choice| choice.reference().clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            attachment.begin_sort_visit(&doc, &Rc::new(())).err(),
            Some(MetadataError::ForeignSession)
        );
        assert!(attachment
            .authenticated_schema(&doc, &session, &first, &source, &first_lease)
            .is_ok());
        let next = attachment.begin_sort_visit(&doc, &session).unwrap();
        assert!(!attachment.revoke_sort_visit(&first));
        assert_eq!(
            attachment.sort_lease(&doc, &session, &first, &source).err(),
            Some(MetadataError::ForeignSession)
        );
        assert_eq!(
            attachment
                .authenticated_schema(&doc, &session, &next, &source, &first_lease)
                .err(),
            Some(MetadataError::StaleSchema)
        );
        let next_lease = attachment
            .sort_lease(&doc, &session, &next, &source)
            .unwrap();
        let proof = attachment
            .authenticated_schema(&doc, &session, &next, &source, &next_lease)
            .unwrap();
        let actual = proof.text_column_choices().unwrap();
        assert!(actual.iter().map(|c| c.reference()).eq(expected.iter()));
        assert_eq!(
            attachment.sort_lease(&doc, &session, &next, &target).err(),
            Some(MetadataError::InvalidTable)
        );
    }

    #[test]
    fn sort_visit_drop_foreign_attachment_and_same_wire_replacement_fail_closed() {
        let source = id("source");
        let target = id("target");
        let doc = model(&source, &target);
        let session = Rc::new(());
        let mut attachment = initial_provider(&doc, &session, &source);
        let current = attachment.begin_sort_visit(&doc, &session).unwrap();
        let current_lease = attachment
            .sort_lease(&doc, &session, &current, &source)
            .unwrap();
        let mut other = initial_provider(&doc, &session, &source);
        let other_visit = other.begin_sort_visit(&doc, &session).unwrap();
        assert_eq!(
            other.sort_lease(&doc, &session, &current, &source).err(),
            Some(MetadataError::ForeignSession)
        );
        assert_eq!(
            other
                .authenticated_schema(&doc, &session, &other_visit, &source, &current_lease)
                .err(),
            Some(MetadataError::StaleSchema)
        );

        let replacement = doc.clone();
        assert_eq!(replacement, doc);
        assert_eq!(
            attachment.begin_sort_visit(&replacement, &session).err(),
            Some(MetadataError::ForeignDocument)
        );
        assert!(attachment
            .authenticated_schema(&doc, &session, &current, &source, &current_lease)
            .is_ok());
        let liveness = attachment.live_visit.clone();
        drop(current);
        assert!(liveness.upgrade().is_none(), "a lease must not own a visit");
        let reentry = attachment.begin_sort_visit(&doc, &session).unwrap();
        assert_eq!(
            attachment
                .authenticated_schema(&doc, &session, &reentry, &source, &current_lease)
                .err(),
            Some(MetadataError::StaleSchema)
        );
        let reentry_lease = attachment
            .sort_lease(&doc, &session, &reentry, &source)
            .unwrap();
        attachment.invalidate_sort_visits();
        assert_eq!(
            attachment
                .sort_lease(&doc, &session, &reentry, &source)
                .err(),
            Some(MetadataError::ForeignSession)
        );
        let occupancy = Arc::downgrade(&attachment.installation);
        drop(attachment);
        assert!(
            occupancy.upgrade().is_none(),
            "retained visits and leases cannot keep the installation occupied"
        );
        drop((reentry, reentry_lease));
    }

    #[test]
    fn sort_visit_schema_drift_rejects_old_lease_before_owner_revocation() {
        let source = id("source");
        let target = id("target");
        let doc = model(&source, &target);
        let session = Rc::new(());
        let mut attachment = initial_provider(&doc, &session, &source);
        let old = attachment.begin_sort_visit(&doc, &session).unwrap();
        let old_lease = attachment
            .sort_lease(&doc, &session, &old, &source)
            .unwrap();
        let (schema_id, revision, columns) = {
            let schema = attachment
                .authority
                .issuer
                .schema(&doc, &session, &source)
                .unwrap();
            (
                schema.id().clone(),
                schema.revision().clone(),
                schema
                    .columns()
                    .iter()
                    .map(|column| {
                        let mut spec = column.spec().clone();
                        spec.caption = "Renamed heading".into();
                        ColumnChange::Keep {
                            id: column.id().clone(),
                            spec,
                        }
                    })
                    .collect(),
            )
        };
        let staged = attachment
            .authority
            .issuer
            .stage_schema_change(
                &doc,
                &session,
                &source,
                SchemaChange::Replace {
                    expected: revision.clone(),
                    columns,
                },
            )
            .unwrap();
        attachment
            .authority
            .issuer
            .apply_schema_change(&doc, &session, staged)
            .unwrap();
        assert_eq!(
            attachment
                .authenticated_schema(&doc, &session, &old, &source, &old_lease)
                .err(),
            Some(MetadataError::StaleSchema),
        );

        attachment.invalidate_sort_visits();
        let next = attachment.begin_sort_visit(&doc, &session).unwrap();
        let receipt = attachment
            .sort_lease(&doc, &session, &next, &source)
            .unwrap();
        let schema = attachment
            .authority
            .issuer
            .schema(&doc, &session, &source)
            .unwrap();
        assert_eq!(schema.id(), &schema_id);
        assert_ne!(schema.revision(), &revision);
        assert_eq!(schema.columns()[0].spec().caption, "Renamed heading");
        assert!(attachment
            .authenticated_schema(&doc, &session, &next, &source, &receipt)
            .is_ok());

        let retired = attachment
            .authority
            .issuer
            .stage_schema_change(
                &doc,
                &session,
                &source,
                SchemaChange::Retire {
                    expected: schema.revision().clone(),
                },
            )
            .unwrap();
        attachment
            .authority
            .issuer
            .apply_schema_change(&doc, &session, retired)
            .unwrap();
        attachment.invalidate_sort_visits();
        assert_eq!(
            attachment.begin_sort_visit(&doc, &session).err(),
            Some(MetadataError::SchemaUnavailable),
        );
    }

    #[test]
    fn sort_visit_apply_reborrows_and_retires_only_on_success() {
        let source = id("source");
        let target = id("target");
        let mut draft =
            WorkflowDraft::new("Sort visit", EditorSession::new(model(&source, &target)));
        let session = Rc::new(());
        let define = draft
            .stage_native_sort_define(&session, &source, columns())
            .unwrap();
        let (mut attachment, _) = draft.apply_native_sort_define(&session, define).unwrap();
        let doc = draft.editor().document();
        let workflow = doc.id().clone();
        let mut detached = initial_provider(doc, &session, &source);
        let detached_visit = detached.begin_sort_visit(doc, &session).unwrap();
        let detached_lease = detached
            .sort_lease(doc, &session, &detached_visit, &source)
            .unwrap();
        let retired = attachment.begin_sort_visit(doc, &session).unwrap();
        let retired_lease = attachment
            .sort_lease(doc, &session, &retired, &source)
            .unwrap();
        let active = attachment.begin_sort_visit(doc, &session).unwrap();
        let lease = attachment
            .sort_lease(doc, &session, &active, &source)
            .unwrap();
        let fields = sort_authoring_fields().unwrap();
        let literal = {
            let proof = attachment
                .authenticated_schema(doc, &session, &active, &source, &lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            let keys = [SortKey {
                column: choices[1].reference().clone(),
                direction: SortDirection::Desc,
            }];
            let literal = build_sort_literal(doc, &source, &proof, &keys).unwrap();
            let staged =
                stage_sort_authoring(fields, &literal, doc, &source, &target, Some(&proof))
                    .unwrap();
            assert_eq!(staged.source(), &source);
            assert_eq!(staged.destination(), &target);
            assert!(staged.keys()[0].column == keys[0].column);
            literal
        };
        let request = |literal| SortInsertion {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision: 7,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("sort_step"),
            fields,
            literal,
            source: &source,
            destination: &target,
        };
        let wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        assert_eq!(
            detached.apply_sort(
                &mut draft,
                request(&literal),
                &session,
                &detached_visit,
                &detached_lease,
            ),
            Err(SortInsertIssue::Authority(MetadataError::ForeignDocument))
        );
        assert_eq!(
            attachment.apply_sort(
                &mut draft,
                request(&literal),
                &session,
                &retired,
                &retired_lease,
            ),
            Err(SortInsertIssue::Authority(MetadataError::ForeignSession))
        );
        assert_eq!(
            attachment.apply_sort(
                &mut draft,
                request(&literal),
                &session,
                &active,
                &retired_lease,
            ),
            Err(SortInsertIssue::Authority(MetadataError::StaleSchema))
        );
        assert_eq!(
            attachment.apply_sort(&mut draft, request("not JSON"), &session, &active, &lease),
            Err(SortInsertIssue::Binding(SortBindingIssue::InvalidJson))
        );
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
        attachment
            .apply_sort(&mut draft, request(&literal), &session, &active, &lease)
            .unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(
            attachment
                .sort_lease(draft.editor().document(), &session, &active, &source)
                .err(),
            Some(MetadataError::ForeignSession)
        );
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().history_state(), history);
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(
            attachment
                .begin_sort_visit(draft.editor().document(), &session)
                .err(),
            Some(MetadataError::ForeignDocument)
        );
    }
}
