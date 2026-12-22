//! Dual-source Join authoring on one existing native schema installation.
//! Only this visit can reborrow its ordered subject pair. No insertion,
//! output publication, row access, or row identities are provided here.

use std::rc::{Rc, Weak};
use std::sync::{Arc, Weak as InstallationWeak};

use super::{AuthenticatedSchema, MetadataError, NativeSortSchemaAttachment, SortSchemaLease};
use crate::workflow::WorkflowDraft;
use crate::Id;

/// Owns one explicit Join form visit but neither issuer nor reusable grant.
pub struct JoinConsumerVisit {
    live: Rc<()>,
    installation: InstallationWeak<()>,
    sources: [Id; 2],
}

/// Private pins for both subjects of the same Join visit. These do not keep
/// the visit alive and are not accepted by the single-source operations.
pub struct JoinSourceLease {
    visit: Weak<()>,
    pins: [SortSchemaLease; 2],
}

impl NativeSortSchemaAttachment {
    /// Open a Join form for two already registered, distinct Input tables on
    /// the installed issuer. A failed open does not retire an active visit.
    pub fn begin_join_visit(
        &mut self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        sources: [&Id; 2],
    ) -> Result<JoinConsumerVisit, MetadataError> {
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        let [left, right] = sources;
        if left == right {
            return Err(MetadataError::InvalidTable);
        }
        let document = draft.editor().document();
        self.authority.issuer.schema(document, session, left)?;
        self.authority.issuer.schema(document, session, right)?;
        self.invalidate_sort_visits();
        let live = Rc::new(());
        self.join_visit = Rc::downgrade(&live);
        Ok(JoinConsumerVisit {
            live,
            installation: Arc::downgrade(&self.installation),
            sources: [left.clone(), right.clone()],
        })
    }

    fn require_join_visit(&self, visit: &JoinConsumerVisit) -> Result<(), MetadataError> {
        if visit
            .installation
            .ptr_eq(&Arc::downgrade(&self.installation))
            && self.join_visit.ptr_eq(&Rc::downgrade(&visit.live))
        {
            Ok(())
        } else {
            Err(MetadataError::ForeignSession)
        }
    }

    /// Captures both pins from the same document/session/visit; neither pin
    /// can be extracted, substituted for another operation, or serialized.
    pub fn join_source_lease(
        &self,
        draft: &WorkflowDraft,
        session: &Rc<()>,
        visit: &JoinConsumerVisit,
    ) -> Result<JoinSourceLease, MetadataError> {
        self.require_join_visit(visit)?;
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        let document = draft.editor().document();
        let [left, right] = &visit.sources;
        let pin = |table: &Id| {
            self.authority
                .lease(document, session, &self.authority.visit, table)
        };
        Ok(JoinSourceLease {
            visit: Rc::downgrade(&visit.live),
            pins: [pin(left)?, pin(right)?],
        })
    }

    /// Borrow both schemas synchronously in order. Failure on either side
    /// returns no part of the pair and cannot refresh the original pins.
    pub fn join_schemas<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a JoinConsumerVisit,
        lease: &'a JoinSourceLease,
    ) -> Result<[AuthenticatedSchema<'a>; 2], MetadataError> {
        self.require_join_visit(visit)?;
        if !draft.has_native_sort_attachment(self) {
            return Err(MetadataError::ForeignDocument);
        }
        if !lease.visit.ptr_eq(&Rc::downgrade(&visit.live)) {
            return Err(MetadataError::ForeignSession);
        }
        let document = draft.editor().document();
        let [left, right] = &visit.sources;
        let [left_pin, right_pin] = &lease.pins;
        Ok([
            self.authority.authenticated_schema(
                document,
                session,
                &self.authority.visit,
                left,
                left_pin,
            )?,
            self.authority.authenticated_schema(
                document,
                session,
                &self.authority.visit,
                right,
                right_pin,
            )?,
        ])
    }

    /// Cancel/close only the active visit. A delayed close cannot replace
    /// the current form's visit or revoke its lease.
    pub fn revoke_join_visit(&mut self, visit: &JoinConsumerVisit) -> bool {
        if self.require_join_visit(visit).is_err() {
            return false;
        }
        self.invalidate_sort_visits();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{
        column_identity::authoring_provider::{ColumnChange, ColumnSpec, SchemaChange},
        group_join::{
            join::{
                join_v1_fields, stage_join_choices, verify_join_draft, JoinDraft,
                JoinLiteralRequest,
            },
            RemainingProof,
        },
    };
    use crate::{EditorSession, Scalar, Scope, Variable, WorkflowDocument};

    fn id(text: &str) -> Id {
        Id::new(text).unwrap()
    }

    fn column(caption: &str) -> ColumnSpec {
        ColumnSpec {
            caption: caption.into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        }
    }

    struct Fixture {
        draft: WorkflowDraft,
        session: Rc<()>,
        left: Id,
        right: Id,
        matched: Id,
        unmatched: Id,
    }

    impl Fixture {
        fn new() -> Self {
            let left = id("left_source");
            let right = id("right_source");
            let matched = id("matched");
            let unmatched = id("unmatched");
            let document = WorkflowDocument::with_variables(
                id("join_workflow"),
                7,
                vec![],
                [
                    (&left, Scope::Input),
                    (&right, Scope::Input),
                    (&matched, Scope::Output),
                    (&unmatched, Scope::Local),
                ]
                .into_iter()
                .map(|(id, scope)| Variable {
                    id: id.clone(),
                    name: "Same table label".into(),
                    ty: Scalar::DataTable,
                    scope,
                })
                .collect(),
            )
            .unwrap();
            Self {
                draft: WorkflowDraft::new("Join authoring", EditorSession::new(document)),
                session: Rc::new(()),
                left,
                right,
                matched,
                unmatched,
            }
        }

        fn sources(&self) -> [&Id; 2] {
            [&self.left, &self.right]
        }

        fn install(&mut self) -> NativeSortSchemaAttachment {
            let request = self
                .draft
                .stage_native_sort_define(&self.session, &self.left, vec![column("Same key")])
                .unwrap();
            let (mut publisher, _) = self
                .draft
                .apply_native_sort_define(&self.session, request)
                .unwrap();
            publisher
                .change_described_schema(
                    self.draft.editor().document(),
                    &self.session,
                    &self.right,
                    SchemaChange::Define(vec![column("Same key")]),
                )
                .unwrap();
            publisher
        }
    }

    #[test]
    fn separate_real_subjects_can_stage_keys_but_not_create_a_join() {
        let mut f = Fixture::new();
        let baseline = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut provider = f.install();
        let sources = f.sources();
        let destinations = [&f.matched, &f.unmatched];
        let visit = provider
            .begin_join_visit(&f.draft, &f.session, sources)
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let [left, right] = provider
            .join_schemas(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        let a_keys = left.text_column_choices().unwrap();
        let b_keys = right.text_column_choices().unwrap();
        assert_eq!(a_keys[0].caption(), b_keys[0].caption());
        assert_ne!(a_keys[0].reference(), b_keys[0].reference());
        let pairs = [(&a_keys[0], &b_keys[0])];
        let document = f.draft.editor().document();
        let fields = join_v1_fields().unwrap();
        let options = stage_join_choices(
            document,
            fields,
            JoinLiteralRequest {
                sources,
                destinations,
                current: [&left, &right],
                pairs: &pairs,
            },
        )
        .unwrap();
        assert_eq!(
            options.paired_keys().next(),
            Some((a_keys[0].reference(), b_keys[0].reference()))
        );
        assert_eq!(
            verify_join_draft(
                document,
                fields,
                JoinDraft {
                    sources,
                    destinations,
                    current: [Some(&left), Some(&right)],
                    options: &options,
                },
            ),
            Ok(RemainingProof::OutputColumnsAndRowSnapshot)
        );
        assert!(f.draft.editor().document().body().is_empty());
        assert_eq!(f.draft.to_bytes().unwrap(), baseline);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn either_side_change_foreign_draft_and_old_visit_refuse_the_whole_pair() {
        let mut f = Fixture::new();
        let mut provider = f.install();
        let visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        assert_eq!(
            provider
                .begin_join_visit(&f.draft, &f.session, [&f.left, &f.left])
                .err(),
            Some(MetadataError::InvalidTable)
        );
        assert!(provider
            .join_schemas(&f.draft, &f.session, &visit, &lease)
            .is_ok());
        assert_eq!(
            provider
                .join_schemas(&f.draft, &Rc::new(()), &visit, &lease)
                .err(),
            Some(MetadataError::ForeignSession)
        );
        assert_eq!(
            provider
                .join_schemas(&Fixture::new().draft, &f.session, &visit, &lease)
                .err(),
            Some(MetadataError::ForeignDocument)
        );

        for source in [&f.right, &f.left] {
            let doc = f.draft.editor().document();
            let described = provider.describe_schema(doc, &f.session, source).unwrap();
            let change = SchemaChange::Replace {
                expected: described.revision().clone(),
                columns: vec![ColumnChange::Keep {
                    id: described.columns()[0].id().clone(),
                    spec: column("Revised caption"),
                }],
            };
            let active = provider
                .begin_join_visit(&f.draft, &f.session, f.sources())
                .unwrap();
            let active_lease = provider
                .join_source_lease(&f.draft, &f.session, &active)
                .unwrap();
            assert!(!provider.revoke_join_visit(&visit));
            assert_eq!(
                provider
                    .join_schemas(&f.draft, &f.session, &active, &lease)
                    .err(),
                Some(MetadataError::ForeignSession)
            );
            provider
                .change_described_schema(doc, &f.session, source, change)
                .unwrap();
            assert_eq!(
                provider
                    .join_schemas(&f.draft, &f.session, &active, &active_lease)
                    .err(),
                Some(MetadataError::ForeignSession)
            );
        }
        let active = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let active_lease = provider
            .join_source_lease(&f.draft, &f.session, &active)
            .unwrap();
        assert!(provider.revoke_join_visit(&active));
        assert_eq!(
            provider
                .join_schemas(&f.draft, &f.session, &active, &active_lease)
                .err(),
            Some(MetadataError::ForeignSession)
        );
    }
}
