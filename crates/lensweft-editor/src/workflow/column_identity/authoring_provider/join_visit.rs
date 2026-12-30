//! Dual-source Join authoring on one existing native schema installation.
//! Only this visit can reborrow its ordered subject pair. No insertion,
//! output publication, row access, or row identities are provided here.

use std::rc::{Rc, Weak};
use std::sync::{Arc, Weak as InstallationWeak};

use super::{
    AuthenticatedSchema, ColumnMetadata, MetadataError, NativeSortSchemaAttachment, SortSchemaLease,
};
use crate::workflow::group_join::{
    join::{join_v1_fields, verify_join_draft, JoinDraft, JoinOptions},
    DraftIssue, RemainingProof,
};
use crate::workflow::WorkflowDraft;
use crate::Id;

mod dataset;
mod form;
mod row_draft;
pub use row_draft::{
    JoinInputColumn, JoinInputDraft, JoinInputDraftError, JoinInputIncomplete, JoinInputRowDraft,
    JoinInputRowToken, JoinInputSide,
};
mod insertion;
mod typed;
pub use dataset::{
    CheckedSyntheticJoinRequest, JoinDatasetError, JoinDatasetLease, JoinDatasetResult,
    JoinDatasetResultLease, JoinDatasetRow, JoinDatasetRunError, JoinDatasetSnapshotRevision,
    JoinDatasetSourceIds, JoinDatasetTable, JoinDiagnosticView, JoinProjectionSelectionError,
    JoinResultInspection, JoinResultProjection, JoinResultSide, JoinRowId, SyntheticJoinCell,
    SyntheticJoinRequest, SyntheticJoinRow,
};
pub use form::{
    JoinFormChoices, JoinFormColumnChoice, JoinFormSelection, JoinFormStage, JoinSavedFormStage,
    PreparedJoinForm,
};
pub use insertion::{
    JoinApplyIssue, JoinInsertionApply, JoinInsertionStage, JoinSavedApply, JoinSavedStage,
    StagedJoinInsertion, StagedSavedJoin,
};
pub use typed::{
    CompareStage, StagedCompare, StagedTypedJoin, TypedJoinApplyIssue, TypedJoinStage,
};

/// Owns one explicit Join form visit but neither issuer nor reusable grant.
pub struct JoinConsumerVisit {
    live: Rc<()>,
    installation: InstallationWeak<()>,
    sources: [Id; 2],
    dataset: dataset::JoinDatasetState,
}

/// Private pins for both subjects of the same Join visit. These do not keep
/// the visit alive and are not accepted by the single-source operations.
pub struct JoinSourceLease {
    visit: Weak<()>,
    identity: Rc<()>,
    pins: [SortSchemaLease; 2],
}

/// One source column in the advisory Join preview. The column ID remains a
/// source identity; it is never an issued output ColumnId.
pub struct JoinDeclaredColumn<'a> {
    source: &'a Id,
    column: &'a ColumnMetadata,
}

impl<'a> JoinDeclaredColumn<'a> {
    pub fn source(&self) -> &'a Id {
        self.source
    }

    pub fn column(&self) -> &'a ColumnMetadata {
        self.column
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinProjectionError {
    Metadata(MetadataError),
    Draft(DraftIssue),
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
            dataset: dataset::JoinDatasetState::default(),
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
            identity: Rc::new(()),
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

    /// Preview the declared matched-table columns from the real, live dual
    /// source visit: all left columns, then right non-key columns in issuer
    /// order. This is authoring metadata only, not a complete output proof.
    /// It cannot establish a row snapshot, issue any output column or row
    /// identity, create a Join action, or grant access to a table's contents.
    pub fn join_declared_projection<'a>(
        &'a self,
        draft: &'a WorkflowDraft,
        session: &Rc<()>,
        visit: &'a JoinConsumerVisit,
        lease: &'a JoinSourceLease,
        destinations: [&Id; 2],
        options: &JoinOptions,
    ) -> Result<Vec<JoinDeclaredColumn<'a>>, JoinProjectionError> {
        use JoinProjectionError::{Draft, Metadata};

        // Reborrow both exact source proofs. A saved option or descriptive
        // schema cannot be substituted for a genuine active Join visit.
        let [left, right] = self
            .join_schemas(draft, session, visit, lease)
            .map_err(Metadata)?;
        let document = draft.editor().document();
        let [left_id, right_id] = &visit.sources;
        let fields = join_v1_fields().ok_or(Draft(DraftIssue::DirectedFields))?;
        let remaining = verify_join_draft(
            document,
            fields,
            JoinDraft {
                sources: [left_id, right_id],
                destinations,
                current: [Some(&left), Some(&right)],
                options,
            },
        )
        .map_err(Draft)?;
        match remaining {
            RemainingProof::OutputColumnsAndRowSnapshot => {}
            RemainingProof::OutputColumns => return Err(Draft(DraftIssue::MissingOutputMetadata)),
        }

        // Read complete declared metadata from that same current issuer,
        // not an iterator of visible captions. Missing or unavailable
        // metadata makes the preview incomplete and therefore refused.
        let left = self
            .describe_schema(document, session, left_id)
            .map_err(Metadata)?;
        let right = self
            .describe_schema(document, session, right_id)
            .map_err(Metadata)?;
        if left
            .columns()
            .iter()
            .chain(right.columns())
            .any(|column| !column.spec().available)
        {
            return Err(Draft(DraftIssue::MissingOutputMetadata));
        }

        // Only exact authenticated right key IDs are omitted. Keep types,
        // nullability and source identities from the original issuer;
        // captions are never used to pick a column or construct an ID.
        let right_keys: Vec<_> = options.paired_keys().map(|(_, key)| key).collect();
        Ok(left
            .columns()
            .iter()
            .map(|column| JoinDeclaredColumn {
                source: left_id,
                column,
            })
            .chain(
                right
                    .columns()
                    .iter()
                    .filter(|column| {
                        !right_keys
                            .iter()
                            .any(|key| key.matches_column_id(column.id().as_str()))
                    })
                    .map(|column| JoinDeclaredColumn {
                        source: right_id,
                        column,
                    }),
            )
            .collect())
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
        column_identity::{
            authoring_provider::{ColumnChange, ColumnSpec, SchemaChange},
            ColumnRef,
        },
        group_join::join::{stage_join_choices, JoinLiteralRequest},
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
            self.install_columns(vec![column("Same key")], vec![column("Same key")])
        }

        fn install_columns(
            &mut self,
            left: Vec<ColumnSpec>,
            right: Vec<ColumnSpec>,
        ) -> NativeSortSchemaAttachment {
            let request = self
                .draft
                .stage_native_sort_define(&self.session, &self.left, left)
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
                    SchemaChange::Define(right),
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

    fn typed(caption: &str, kind: Scalar, nullable: bool) -> ColumnSpec {
        ColumnSpec {
            kind,
            nullable,
            ..column(caption)
        }
    }

    fn staged_options(
        f: &Fixture,
        provider: &NativeSortSchemaAttachment,
        visit: &JoinConsumerVisit,
        lease: &JoinSourceLease,
    ) -> JoinOptions {
        let [left, right] = provider
            .join_schemas(&f.draft, &f.session, visit, lease)
            .unwrap();
        let left_keys = left.text_column_choices().unwrap();
        let right_keys = right.text_column_choices().unwrap();
        stage_join_choices(
            f.draft.editor().document(),
            join_v1_fields().unwrap(),
            JoinLiteralRequest {
                sources: f.sources(),
                destinations: [&f.matched, &f.unmatched],
                current: [&left, &right],
                pairs: &[(&left_keys[0], &right_keys[0])],
            },
        )
        .unwrap()
    }

    #[test]
    fn declared_join_projection_preserves_issued_source_columns_and_never_publishes() {
        let mut f = Fixture::new();
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut provider = f.install_columns(
            vec![
                column("Key"),
                typed("Active", Scalar::Boolean, true),
                typed("Due", Scalar::Date, false),
            ],
            vec![typed("Detail", Scalar::Date, true), column("Key")],
        );
        let visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let projected = provider
            .join_declared_projection(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                [&f.matched, &f.unmatched],
                &options,
            )
            .unwrap();
        let document = f.draft.editor().document();
        let left = provider
            .describe_schema(document, &f.session, &f.left)
            .unwrap();
        let right = provider
            .describe_schema(document, &f.session, &f.right)
            .unwrap();
        assert_eq!(
            projected
                .iter()
                .map(|entry| (entry.source(), entry.column().id(), entry.column().spec()))
                .collect::<Vec<_>>(),
            left.columns()
                .iter()
                .map(|column| (&f.left, column.id(), column.spec()))
                .chain(
                    right.columns()[0..1]
                        .iter()
                        .map(|column| { (&f.right, column.id(), column.spec()) })
                )
                .collect::<Vec<_>>()
        );
        let [a, b] = provider
            .join_schemas(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        assert_eq!(
            verify_join_draft(
                document,
                join_v1_fields().unwrap(),
                JoinDraft {
                    sources: f.sources(),
                    destinations: [&f.matched, &f.unmatched],
                    current: [Some(&a), Some(&b)],
                    options: &options,
                },
            ),
            Ok(RemainingProof::OutputColumnsAndRowSnapshot)
        );
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn join_projection_refuses_stale_pair_revoke_and_exact_caption_collision() {
        let mut f = Fixture::new();
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut provider = f.install_columns(
            vec![column("Key"), typed("Detail", Scalar::Boolean, false)],
            vec![column("Key"), typed("Detail ", Scalar::Boolean, true)],
        );
        let visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let project = |provider: &NativeSortSchemaAttachment,
                       visit: &JoinConsumerVisit,
                       lease: &JoinSourceLease,
                       options: &JoinOptions| {
            provider
                .join_declared_projection(
                    &f.draft,
                    &f.session,
                    visit,
                    lease,
                    [&f.matched, &f.unmatched],
                    options,
                )
                .map(|columns| columns.len())
        };
        assert_eq!(project(&provider, &visit, &lease, &options), Ok(3));

        let doc = f.draft.editor().document();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let key = right.columns()[0].id().clone();
        let detail = right.columns()[1].id().clone();
        let change = SchemaChange::Replace {
            expected: right.revision().clone(),
            columns: vec![
                ColumnChange::Keep {
                    id: key.clone(),
                    spec: column("Key"),
                },
                ColumnChange::Keep {
                    id: detail.clone(),
                    spec: typed("Detail", Scalar::Boolean, true),
                },
            ],
        };
        provider
            .change_described_schema(doc, &f.session, &f.right, change)
            .unwrap();
        assert_eq!(
            project(&provider, &visit, &lease, &options),
            Err(JoinProjectionError::Metadata(MetadataError::ForeignSession))
        );
        let active = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let active_lease = provider
            .join_source_lease(&f.draft, &f.session, &active)
            .unwrap();

        // The selected identities predate the rename; fresh visit alone
        // cannot repair a stale serialized pair.
        assert_eq!(
            project(&provider, &active, &active_lease, &options),
            Err(JoinProjectionError::Draft(DraftIssue::Provider(
                crate::workflow::column_identity::ColumnIdentityError::StaleSchema
            )))
        );

        // Obtain current authentic pair claims without copying stale IDs.
        // The options codec is intentionally syntax-only and cannot grant
        // output authority. The projected collision is a separate error.
        let [left, right] = provider
            .join_schemas(&f.draft, &f.session, &active, &active_lease)
            .unwrap();
        let a = left.text_column_choices().unwrap();
        let b = right.text_column_choices().unwrap();
        let raw = serde_json::json!({
            "kind": "literal",
            "value": {"type": "List", "value": [{
                "type": "Record",
                "value": {
                    "left": a[0].reference().tagged_record(),
                    "right": b[0].reference().tagged_record(),
                }
            }]}
        });
        let fresh = crate::workflow::group_join::join::parse_join_options(
            &raw.to_string(),
            r#"{"kind":"literal","value":{"type":"Text","value":"inner"}}"#,
            r#"{"kind":"literal","value":{"type":"Text","value":"one_to_one"}}"#,
        )
        .unwrap();
        assert_eq!(
            project(&provider, &active, &active_lease, &fresh),
            Err(JoinProjectionError::Draft(
                DraftIssue::OutputColumnCollision
            ))
        );
        assert!(provider.revoke_join_visit(&active));
        assert_eq!(
            project(&provider, &active, &active_lease, &fresh),
            Err(JoinProjectionError::Metadata(MetadataError::ForeignSession))
        );
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    fn row(
        schema: &crate::workflow::column_identity::authoring_provider::TableMetadata,
        cells: Vec<SyntheticJoinCell>,
    ) -> SyntheticJoinRow {
        assert_eq!(schema.columns().len(), cells.len());
        schema
            .columns()
            .iter()
            .map(|column| column.id().clone())
            .zip(cells)
            .collect()
    }

    fn text(value: &str) -> SyntheticJoinCell {
        SyntheticJoinCell::Text(value.into())
    }

    #[test]
    fn synthetic_join_publishes_fresh_typed_outputs_and_content_free_row_diagnostics() {
        let mut f = Fixture::new();
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut provider = f.install_columns(
            vec![column("Key"), typed("Flag", Scalar::Boolean, true)],
            vec![typed("Detail", Scalar::Text, true), column("Key")],
        );
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        // Key choice must be exact "Key", not the first right Text column
        // (Detail is nullable and therefore ineligible).
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let source_schema_ids = [left.id().clone(), right.id().clone()];
        let source_column_ids: Vec<_> = left
            .columns()
            .iter()
            .chain(right.columns())
            .map(|c| c.id().clone())
            .collect();
        let inputs = [
            vec![
                row(left, vec![text("Z"), SyntheticJoinCell::Boolean(true)]),
                row(left, vec![text("Đ"), SyntheticJoinCell::Null]),
                row(
                    left,
                    vec![text("odd-left-secret"), SyntheticJoinCell::Boolean(false)],
                ),
            ],
            vec![
                row(right, vec![text("second"), text("Đ")]),
                row(right, vec![text("first"), text("Z")]),
                row(right, vec![text("odd-right-secret"), text("absent")]),
            ],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, inputs)
            .unwrap();
        let source_ids = provider
            .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap()
            .map(|(revision, ids)| {
                (
                    revision.as_str().to_owned(),
                    ids.into_iter()
                        .map(|id| id.as_str().to_owned())
                        .collect::<Vec<_>>(),
                )
            });
        assert_ne!(source_ids[0].0, source_ids[1].0);
        let source_row_ids: std::collections::HashSet<_> =
            source_ids.iter().flat_map(|(_, ids)| ids.iter()).collect();
        assert_eq!(source_row_ids.len(), 6);
        let receipt = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                SyntheticJoinRequest {
                    dataset: &dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &options,
                },
            )
            .unwrap();
        let result = provider
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .unwrap();
        assert_eq!(result.matched().destination(), &f.matched);
        assert_eq!(result.unmatched().destination(), &f.unmatched);
        assert_eq!(
            result
                .matched()
                .schema()
                .columns()
                .iter()
                .map(|column| {
                    let spec = column.spec();
                    (spec.caption.as_str(), spec.kind, spec.nullable)
                })
                .collect::<Vec<_>>(),
            [
                ("Key", Scalar::Text, false),
                ("Flag", Scalar::Boolean, true),
                ("Detail", Scalar::Text, true)
            ]
        );
        assert_eq!(
            result
                .matched()
                .rows()
                .iter()
                .map(JoinDatasetRow::cells)
                .collect::<Vec<_>>(),
            [
                &[text("Z"), SyntheticJoinCell::Boolean(true), text("first")][..],
                &[text("Đ"), SyntheticJoinCell::Null, text("second")][..],
            ]
        );
        assert_eq!(
            result
                .unmatched()
                .schema()
                .columns()
                .iter()
                .map(|column| {
                    let spec = column.spec();
                    (spec.caption.as_str(), spec.kind, spec.nullable)
                })
                .collect::<Vec<_>>(),
            [
                ("side", Scalar::Text, false),
                ("row_id", Scalar::Text, false),
                ("reason", Scalar::Text, false)
            ]
        );
        assert_eq!(
            result
                .unmatched()
                .rows()
                .iter()
                .map(JoinDatasetRow::cells)
                .collect::<Vec<_>>(),
            [
                &[text("left"), text(&source_ids[0].1[2]), text("no_match")][..],
                &[text("right"), text(&source_ids[1].1[2]), text("no_match")][..],
            ]
        );
        let output_tables = [result.matched(), result.unmatched()];
        assert_ne!(
            output_tables[0].schema().id(),
            output_tables[1].schema().id()
        );
        let mut new_row_ids = std::collections::HashSet::new();
        let mut new_column_ids = std::collections::HashSet::new();
        for output in output_tables {
            assert!(!source_schema_ids.contains(output.schema().id()));
            for column in output.schema().columns() {
                assert!(!source_column_ids.contains(column.id()));
                assert!(new_column_ids.insert(column.id()));
            }
            for row in output.rows() {
                assert!(source_row_ids
                    .iter()
                    .all(|id| id.as_str() != row.id().as_str()));
                assert!(new_row_ids.insert(row.id().as_str()));
            }
        }
        assert_eq!(new_column_ids.len(), 6);
        assert_eq!(new_row_ids.len(), 4);
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn synthetic_join_refuses_duplicate_keys_wrong_cells_alias_and_retires_replaced_snapshots() {
        let mut f = Fixture::new();
        let mut provider = f.install();
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let make_rows =
            |p: &NativeSortSchemaAttachment, left_keys: &[&str], right_keys: &[&str]| {
                let doc = f.draft.editor().document();
                let left = p.describe_schema(doc, &f.session, &f.left).unwrap();
                let right = p.describe_schema(doc, &f.session, &f.right).unwrap();
                [
                    left_keys
                        .iter()
                        .map(|key| row(left, vec![text(key)]))
                        .collect(),
                    right_keys
                        .iter()
                        .map(|key| row(right, vec![text(key)]))
                        .collect(),
                ]
            };
        let inputs = make_rows(&provider, &["same"], &["same"]);
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, inputs)
            .unwrap();
        let old_source_ids = provider
            .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap()
            .map(|(revision, ids)| (revision.as_str().to_owned(), ids[0].as_str().to_owned()));
        let receipt = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                SyntheticJoinRequest {
                    dataset: &dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &options,
                },
            )
            .unwrap();
        let existing_output_id = provider
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .unwrap()
            .matched()
            .rows()[0]
            .id()
            .as_str()
            .to_owned();
        let bad = make_rows(&provider, &["same"], &["same"]);
        let [mut a, b] = bad;
        a[0][0].1 = SyntheticJoinCell::Null;
        assert_eq!(
            provider
                .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, [a, b],)
                .err(),
            Some(JoinDatasetError::InvalidCell)
        );
        let wrong = make_rows(&provider, &["same"], &["same"]);
        let [mut a, b] = wrong;
        a[0][0].0 = b[0][0].0.clone();
        assert_eq!(
            provider
                .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, [a, b],)
                .err(),
            Some(JoinDatasetError::InvalidColumn)
        );
        assert_eq!(
            provider
                .publish_synthetic_join_result(
                    &f.draft,
                    &f.session,
                    &mut visit,
                    &lease,
                    SyntheticJoinRequest {
                        dataset: &dataset,
                        destinations: [&f.matched, &f.matched],
                        options: &options,
                    },
                )
                .err(),
            Some(JoinDatasetError::Projection(JoinProjectionError::Draft(
                DraftIssue::Provider(
                    crate::workflow::column_identity::ColumnIdentityError::DestinationCollision
                )
            )))
        );
        assert_eq!(
            provider
                .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
                .unwrap()
                .matched()
                .rows()[0]
                .id()
                .as_str(),
            existing_output_id
        );
        // Actual replacement creates a new immutable pair (and retires both
        // old snapshot and old result) even if row content is unchanged.
        let duplicate = make_rows(&provider, &["same", "same"], &["same"]);
        let new = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, duplicate)
            .unwrap();
        assert_eq!(
            provider
                .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
                .err(),
            Some(JoinDatasetError::StaleDataset)
        );
        assert_eq!(
            provider
                .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &new, &receipt)
                .err(),
            Some(JoinDatasetError::StaleDataset)
        );
        let ids = provider
            .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &new)
            .unwrap();
        assert_ne!(ids[0].0.as_str(), old_source_ids[0].0);
        assert_ne!(ids[1].0.as_str(), old_source_ids[1].0);
        for (index, (_, row_ids)) in ids.into_iter().enumerate() {
            assert!(row_ids
                .iter()
                .all(|id| id.as_str() != old_source_ids[index].1));
        }
        assert_eq!(
            provider
                .publish_synthetic_join_result(
                    &f.draft,
                    &f.session,
                    &mut visit,
                    &lease,
                    SyntheticJoinRequest {
                        dataset: &new,
                        destinations: [&f.matched, &f.unmatched],
                        options: &options,
                    },
                )
                .err(),
            Some(JoinDatasetError::DuplicateKey)
        );
        assert!(provider.revoke_join_visit(&visit));
        assert_eq!(
            provider
                .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &new)
                .err(),
            Some(JoinDatasetError::Metadata(MetadataError::ForeignSession))
        );
    }

    #[test]
    fn synthetic_join_snapshot_rejects_foreign_session_and_schema_replacement() {
        let mut f = Fixture::new();
        let mut provider = f.install();
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let inputs = [
            vec![row(left, vec![text("a")])],
            vec![row(right, vec![text("A")])],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, inputs)
            .unwrap();
        assert_eq!(
            provider
                .synthetic_join_source_ids(&f.draft, &Rc::new(()), &visit, &lease, &dataset)
                .err(),
            Some(JoinDatasetError::Metadata(MetadataError::ForeignSession))
        );
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let old_key = right.columns()[0].id().clone();
        let change = SchemaChange::Replace {
            expected: right.revision().clone(),
            columns: vec![ColumnChange::Keep {
                id: old_key,
                spec: column("Renamed"),
            }],
        };
        provider
            .change_described_schema(doc, &f.session, &f.right, change)
            .unwrap();
        assert_eq!(
            provider
                .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &dataset)
                .err(),
            Some(JoinDatasetError::Metadata(MetadataError::ForeignSession))
        );
        let fresh = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let fresh_lease = provider
            .join_source_lease(&f.draft, &f.session, &fresh)
            .unwrap();
        assert_eq!(
            provider
                .synthetic_join_source_ids(&f.draft, &f.session, &fresh, &fresh_lease, &dataset,)
                .err(),
            Some(JoinDatasetError::StaleDataset)
        );
    }

    #[test]
    fn synthetic_join_original_fence_vetoes_last_publication_without_issuance() {
        let mut f = Fixture::new();
        let mut provider = f.install();
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let inputs = [
            vec![
                row(left, vec![text("same")]),
                row(left, vec![text("only-left")]),
            ],
            vec![
                row(right, vec![text("same")]),
                row(right, vec![text("only-right")]),
            ],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, inputs)
            .unwrap();
        let action = || SyntheticJoinRequest {
            dataset: &dataset,
            destinations: [&f.matched, &f.unmatched],
            options: &options,
        };
        let mut polls = 0;
        let receipt = provider
            .publish_synthetic_join_result_checked(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                CheckedSyntheticJoinRequest {
                    action: action(),
                    check: || {
                        polls += 1;
                        Ok::<(), ()>(())
                    },
                },
            )
            .unwrap();
        assert!(polls > 10, "must poll actual bounded rows and outputs");
        let old_id = provider
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .unwrap()
            .matched()
            .schema()
            .id()
            .clone();
        let next_allocation = provider.authority.issuer.next_allocation;
        let mut interrupted = 0;
        let refusal = provider
            .publish_synthetic_join_result_checked(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                CheckedSyntheticJoinRequest {
                    action: action(),
                    check: || {
                        interrupted += 1;
                        if interrupted == polls {
                            Err("original stop")
                        } else {
                            Ok(())
                        }
                    },
                },
            )
            .err();
        assert_eq!(
            refusal,
            Some(JoinDatasetRunError::Interrupted("original stop"))
        );
        assert_eq!(provider.authority.issuer.next_allocation, next_allocation);
        assert_eq!(
            provider
                .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &receipt,)
                .unwrap()
                .matched()
                .schema()
                .id(),
            &old_id
        );
    }

    fn join_slot(f: &Fixture) -> crate::InsertionSlot {
        let document = f.draft.editor().document();
        crate::InsertionSlot {
            workflow: document.id().clone(),
            revision: document.revision(),
            scope: vec![],
            left: None,
            right: None,
        }
    }

    struct ReadyJoin {
        visit: JoinConsumerVisit,
        lease: JoinSourceLease,
        dataset: JoinDatasetLease,
        result: JoinDatasetResultLease,
        options: JoinOptions,
    }

    fn publish_join(f: &Fixture, provider: &mut NativeSortSchemaAttachment) -> ReadyJoin {
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(f, provider, &visit, &lease);
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let rows = [
            vec![row(
                left,
                vec![text("actual-private-key"), text("left-only")],
            )],
            vec![row(
                right,
                vec![text("actual-private-key"), text("right-only")],
            )],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, rows)
            .unwrap();
        let result = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                SyntheticJoinRequest {
                    dataset: &dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &options,
                },
            )
            .unwrap();
        ReadyJoin {
            visit,
            lease,
            dataset,
            result,
            options,
        }
    }

    fn stage_join_edit(
        f: &Fixture,
        provider: &NativeSortSchemaAttachment,
        ready: &ReadyJoin,
        slot: crate::InsertionSlot,
        destinations: [&Id; 2],
        options: &JoinOptions,
    ) -> Result<StagedJoinInsertion, JoinApplyIssue> {
        provider.stage_join_insertion(
            &f.draft,
            &f.session,
            &ready.visit,
            &ready.lease,
            JoinInsertionStage {
                slot,
                node_id: id("join_node"),
                fields: join_v1_fields().unwrap(),
                action: SyntheticJoinRequest {
                    dataset: &ready.dataset,
                    destinations,
                    options,
                },
                publication: &ready.result,
            },
        )
    }

    #[test]
    fn join_insertion_genuine_published_pair_authors_exact_closed_wire_one_undo_and_cold_readonly()
    {
        use crate::workflow::{decode, OpenedWorkflow};
        use crate::{Command, Node};
        use serde_json::{json, Value};

        let mut f = Fixture::new();
        let mut provider = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let slot = join_slot(&f);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let ready = publish_join(&f, &mut provider);
        let expected_keys = ready
            .options
            .paired_keys()
            .map(|(left, right)| {
                json!({"type":"Record","value":{
                    "left": left.tagged_record(), "right": right.tagged_record(),
                }})
            })
            .collect::<Vec<_>>();
        let published = provider
            .synthetic_join_result(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                &ready.dataset,
                &ready.result,
            )
            .unwrap();
        let output_schema_id = published.matched().schema().id().as_str().to_owned();
        let output_row_id = published.matched().rows()[0].id().as_str().to_owned();
        let staged = stage_join_edit(
            &f,
            &provider,
            &ready,
            slot.clone(),
            [&f.matched, &f.unmatched],
            &ready.options,
        )
        .unwrap();
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
        let undo_before = f.draft.editor().undo_depth();
        provider
            .apply_join_insertion(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinInsertionApply {
                    dataset: &ready.dataset,
                    publication: &ready.result,
                    expected_slot: &slot,
                    staged,
                },
            )
            .unwrap();
        let exact = f.draft.to_bytes().unwrap();
        let wire: Value = serde_json::from_slice(&exact).unwrap();
        let node = crate::all_nodes(f.draft.editor().document().body())
            .next()
            .unwrap();
        let Node::Action { action, .. } = node else {
            panic!("real Join insertion");
        };
        assert_eq!((action.id(), action.version()), ("data.join", 1));
        // Inspect the canonical workflow wire, not a manually authored fixture.
        let step = &wire["body"][0];
        assert_eq!(step["action"], "data.join");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"],
            json!({
                "left": {"kind":"variable","id":f.left.as_str()},
                "right": {"kind":"variable","id":f.right.as_str()},
                "keys": {"kind":"literal","value":{"type":"List","value":expected_keys}},
                "mode": {"kind":"literal","value":{"type":"Text","value":"inner"}},
                "cardinality": {"kind":"literal","value":{"type":"Text","value":"one_to_one"}},
            })
        );
        assert_eq!(
            step["outputs"],
            json!({"table":f.matched.as_str(),"unmatched":f.unmatched.as_str()})
        );
        let wire_text = std::str::from_utf8(&exact).unwrap();
        for forbidden in [
            "actual-private-key",
            "left-only",
            "right-only",
            &output_schema_id,
            &output_row_id,
        ] {
            assert!(!wire_text.contains(forbidden));
        }
        assert_eq!(f.draft.editor().undo_depth(), undo_before + 1);
        assert_eq!(f.draft.editor().document().revision(), slot.revision + 1);
        let OpenedWorkflow::ReadOnly(cold) = decode(&exact).unwrap() else {
            panic!("persisted Join remains read-only without a genuine live publication");
        };
        assert_eq!(cold.original_bytes(), exact);
        // The generic command cannot copy a formerly authorized node.
        let copy = action.clone();
        let mut new_slot = join_slot(&f);
        new_slot.left = Some(id("join_node"));
        assert_eq!(
            f.draft
                .dispatch(Command::InsertAction {
                    slot: new_slot,
                    node_id: id("copy"),
                    action: copy
                })
                .err(),
            Some(crate::EditError::InvalidBinding)
        );
        assert_eq!(f.draft.to_bytes().unwrap(), exact);
        assert!(provider
            .synthetic_join_result(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                &ready.dataset,
                &ready.result,
            )
            .is_err());
        // Undo is one transaction and restores the previous authored graph.
        f.draft.dispatch(Command::Undo).unwrap();
        assert!(f.draft.editor().document().body().is_empty());
        assert_eq!(f.draft.editor().undo_depth(), undo_before);
    }

    #[test]
    fn saved_join_reconfigures_only_new_exact_paired_publication_once() {
        use crate::workflow::{decode, OpenedWorkflow};
        use crate::Command;
        use serde_json::Value;
        let mut f = Fixture::new();
        let mut provider = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let slot = join_slot(&f);
        let old = publish_join(&f, &mut provider);
        let staged = stage_join_edit(
            &f,
            &provider,
            &old,
            slot.clone(),
            [&f.matched, &f.unmatched],
            &old.options,
        )
        .unwrap();
        provider
            .apply_join_insertion(
                &mut f.draft,
                &f.session,
                &old.visit,
                &old.lease,
                JoinInsertionApply {
                    dataset: &old.dataset,
                    publication: &old.result,
                    expected_slot: &slot,
                    staged,
                },
            )
            .unwrap();
        drop(provider);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let undo = f.draft.editor().undo_depth();
        let target = super::super::SavedTableTarget {
            workflow: slot.workflow,
            revision: f.draft.editor().document().revision(),
            node_id: id("join_node"),
        };
        let mut provider = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let ready = publish_join(&f, &mut provider);
        let stage = |publication| {
            provider.stage_saved_join(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinSavedStage {
                    target: target.clone(),
                    action: SyntheticJoinRequest {
                        dataset: &ready.dataset,
                        destinations: [&f.matched, &f.unmatched],
                        options: &ready.options,
                    },
                    publication,
                },
            )
        };
        assert!(stage(&old.result).is_err());
        let wrong = stage(&ready.result).unwrap();
        let valid = stage(&ready.result).unwrap();
        let foreign_lease = provider
            .join_source_lease(&f.draft, &f.session, &ready.visit)
            .unwrap();
        assert!(provider
            .apply_saved_join(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &foreign_lease,
                JoinSavedApply {
                    dataset: &ready.dataset,
                    publication: &ready.result,
                    expected_target: &target,
                    staged: wrong,
                }
            )
            .is_err());
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
        // Same current source pair, newly issued exact source keys and output receipt.
        provider
            .apply_saved_join(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinSavedApply {
                    dataset: &ready.dataset,
                    publication: &ready.result,
                    expected_target: &target,
                    staged: valid,
                },
            )
            .unwrap();
        let after = f.draft.to_bytes().unwrap();
        assert_eq!(f.draft.editor().undo_depth(), undo + 1);
        let wire: Value = serde_json::from_slice(&after).unwrap();
        assert_eq!(wire["body"].as_array().unwrap().len(), 1);
        assert_eq!(wire["body"][0]["id"], "join_node");
        assert_ne!(before, after);
        assert!(!String::from_utf8(after.clone())
            .unwrap()
            .contains("actual-private-key"));
        let OpenedWorkflow::ReadOnly(cold) = decode(&after).unwrap() else {
            panic!("no cold proof")
        };
        assert_eq!(cold.original_bytes(), after);
        assert!(provider
            .synthetic_join_result(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                &ready.dataset,
                &ready.result
            )
            .is_err());
        f.draft.dispatch(Command::Undo).unwrap();
        let mut original: Value = serde_json::from_slice(&before).unwrap();
        let mut restored: Value = serde_json::from_slice(&f.draft.to_bytes().unwrap()).unwrap();
        original.as_object_mut().unwrap().remove("revision");
        restored.as_object_mut().unwrap().remove("revision");
        assert_eq!(original, restored);
        assert_eq!(f.draft.editor().undo_depth(), undo);
    }

    #[test]
    fn join_insertion_rejects_result_config_alias_lease_target_and_renewed_publication() {
        let mut f = Fixture::new();
        let mut provider = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let slot = join_slot(&f);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut ready = publish_join(&f, &mut provider);
        let [left, right] = provider
            .join_schemas(&f.draft, &f.session, &ready.visit, &ready.lease)
            .unwrap();
        let a = left.text_column_choices().unwrap();
        let b = right.text_column_choices().unwrap();
        // Alternative pair would produce a different result. The current
        // genuine publication cannot be borrowed for those changed keys.
        let other = stage_join_choices(
            f.draft.editor().document(),
            join_v1_fields().unwrap(),
            JoinLiteralRequest {
                sources: f.sources(),
                destinations: [&f.matched, &f.unmatched],
                current: [&left, &right],
                pairs: &[(&a[1], &b[1])],
            },
        )
        .unwrap();
        assert_eq!(
            stage_join_edit(
                &f,
                &provider,
                &ready,
                slot.clone(),
                [&f.matched, &f.unmatched],
                &other
            )
            .err(),
            Some(JoinApplyIssue::Dataset(
                JoinDatasetError::ConfigurationChanged
            ))
        );
        assert_eq!(
            stage_join_edit(
                &f,
                &provider,
                &ready,
                slot.clone(),
                [&f.unmatched, &f.matched],
                &ready.options
            )
            .err(),
            Some(JoinApplyIssue::Dataset(
                JoinDatasetError::ConfigurationChanged
            ))
        );
        let staged = stage_join_edit(
            &f,
            &provider,
            &ready,
            slot.clone(),
            [&f.matched, &f.unmatched],
            &ready.options,
        )
        .unwrap();
        let alias = provider
            .join_source_lease(&f.draft, &f.session, &ready.visit)
            .unwrap();
        assert_eq!(
            provider.apply_join_insertion(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &alias,
                JoinInsertionApply {
                    dataset: &ready.dataset,
                    publication: &ready.result,
                    expected_slot: &slot,
                    staged,
                },
            ),
            Err(JoinApplyIssue::Authority(MetadataError::ForeignSession))
        );

        let staged = stage_join_edit(
            &f,
            &provider,
            &ready,
            slot.clone(),
            [&f.matched, &f.unmatched],
            &ready.options,
        )
        .unwrap();
        let mut changed = slot.clone();
        changed.left = Some(id("different_gap"));
        assert_eq!(
            provider.apply_join_insertion(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinInsertionApply {
                    dataset: &ready.dataset,
                    publication: &ready.result,
                    expected_slot: &changed,
                    staged,
                },
            ),
            Err(JoinApplyIssue::TargetChanged)
        );

        let staged = stage_join_edit(
            &f,
            &provider,
            &ready,
            slot.clone(),
            [&f.matched, &f.unmatched],
            &ready.options,
        )
        .unwrap();
        // Even a newly computed identical result has a different publication
        // and cannot impersonate the exact receipt used by Stage.
        let replacement = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut ready.visit,
                &ready.lease,
                SyntheticJoinRequest {
                    dataset: &ready.dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &ready.options,
                },
            )
            .unwrap();
        assert_eq!(
            provider.apply_join_insertion(
                &mut f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinInsertionApply {
                    dataset: &ready.dataset,
                    publication: &replacement,
                    expected_slot: &slot,
                    staged,
                },
            ),
            Err(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset))
        );
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn join_insertion_held_stage_refuses_revoked_visit_and_schema_replacement() {
        let mut f = Fixture::new();
        let mut provider = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let slot = join_slot(&f);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        for replace in [false, true] {
            let ready = publish_join(&f, &mut provider);
            let staged = stage_join_edit(
                &f,
                &provider,
                &ready,
                slot.clone(),
                [&f.matched, &f.unmatched],
                &ready.options,
            )
            .unwrap();
            if replace {
                let doc = f.draft.editor().document();
                let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
                let change = SchemaChange::Replace {
                    expected: right.revision().clone(),
                    columns: vec![
                        ColumnChange::Keep {
                            id: right.columns()[0].id().clone(),
                            spec: column("Key"),
                        },
                        ColumnChange::Keep {
                            id: right.columns()[1].id().clone(),
                            spec: column("Renamed detail"),
                        },
                    ],
                };
                provider
                    .change_described_schema(doc, &f.session, &f.right, change)
                    .unwrap();
            } else {
                assert!(provider.revoke_join_visit(&ready.visit));
            }
            assert_eq!(
                provider.apply_join_insertion(
                    &mut f.draft,
                    &f.session,
                    &ready.visit,
                    &ready.lease,
                    JoinInsertionApply {
                        dataset: &ready.dataset,
                        publication: &ready.result,
                        expected_slot: &slot,
                        staged,
                    },
                ),
                Err(JoinApplyIssue::Authority(MetadataError::ForeignSession))
            );
            assert_eq!(f.draft.to_bytes().unwrap(), before);
            assert_eq!(f.draft.editor().history_state(), history);
        }
    }

    #[test]
    fn join_form_typed_choices_prepare_publish_stage_apply_without_raw_wire_and_undo() {
        use crate::Command;
        let mut f = Fixture::new();
        let mut owner = f.install_columns(
            vec![
                column("Key"),
                column("Left key"),
                typed("Nullable", Scalar::Text, true),
            ],
            vec![
                column("Right key"),
                column("Key"),
                typed("Flag", Scalar::Boolean, false),
            ],
        );
        let doc = f.draft.editor().document();
        let slot = join_slot(&f);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut visit = owner
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = owner
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let left = owner.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = owner.describe_schema(doc, &f.session, &f.right).unwrap();
        // Actual synthetic input on both current sources. There is no default
        // row synthesis or path access when presenting a form.
        let inputs = [
            vec![row(
                left,
                vec![text("x"), text("y"), SyntheticJoinCell::Null],
            )],
            vec![row(
                right,
                vec![text("y"), text("x"), SyntheticJoinCell::Boolean(true)],
            )],
        ];
        let dataset = owner
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, inputs)
            .unwrap();

        let choices = owner
            .join_form_choices(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap();
        assert!(choices
            .fields()
            .into_iter()
            .zip(join_v1_fields().unwrap())
            .all(|(actual, canonical)| std::ptr::eq(actual, canonical)));
        assert_eq!(choices.sources(), f.sources());
        assert_eq!(
            (choices.mode(), choices.cardinality()),
            ("inner", "one_to_one")
        );
        let expected_targets = [f.matched.clone(), f.unmatched.clone()];
        assert_eq!(
            choices.destinations(),
            [&expected_targets[..], &expected_targets[..]]
        );
        let [a, b] = choices.columns();
        assert_eq!(
            a.iter()
                .map(JoinFormColumnChoice::caption)
                .collect::<Vec<_>>(),
            ["Key", "Left key"]
        );
        assert_eq!(
            b.iter()
                .map(JoinFormColumnChoice::caption)
                .collect::<Vec<_>>(),
            ["Right key", "Key"]
        );
        // Equal captions across sources still have different opaque refs.
        assert_eq!(a[0].caption(), b[1].caption());
        assert_ne!(a[0].column(), b[1].column());
        let ordered = [
            (a[1].column().clone(), b[0].column().clone()),
            (a[0].column().clone(), b[1].column().clone()),
        ];
        let prepared = owner
            .prepare_join_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                JoinFormSelection {
                    dataset: &dataset,
                    ordered_pairs: &ordered,
                    destinations: [&f.matched, &f.unmatched],
                },
            )
            .unwrap();
        // Prepare is only typed configuration. The explicit pure publication
        // does the actual authorized bounded in-memory evaluation.
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        let publication = owner
            .publish_join_form(
                &f.draft, &f.session, &mut visit, &lease, &dataset, &prepared,
            )
            .unwrap();
        let result = owner
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &publication)
            .unwrap();
        assert_eq!(
            result.matched().rows()[0].cells(),
            [
                text("x"),
                text("y"),
                SyntheticJoinCell::Null,
                SyntheticJoinCell::Boolean(true),
            ]
        );
        let staged = owner
            .stage_join_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                JoinFormStage {
                    slot: slot.clone(),
                    node_id: id("join_form_node"),
                    dataset: &dataset,
                    prepared: &prepared,
                    publication: &publication,
                },
            )
            .unwrap();
        assert_eq!(f.draft.editor().history_state(), history);
        owner
            .apply_join_insertion(
                &mut f.draft,
                &f.session,
                &visit,
                &lease,
                JoinInsertionApply {
                    dataset: &dataset,
                    publication: &publication,
                    expected_slot: &slot,
                    staged,
                },
            )
            .unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&f.draft.to_bytes().unwrap()).unwrap();
        let actual = wire["body"][0]["inputs"]["keys"]["value"]["value"]
            .as_array()
            .unwrap();
        let expected: Vec<_> = ordered.iter().map(|(left,right)| serde_json::json!({
            "type":"Record","value":{"left":left.tagged_record(),"right":right.tagged_record()},
        })).collect();
        assert_eq!(actual, &expected);
        assert_eq!(f.draft.editor().undo_depth(), 1);
        f.draft.dispatch(Command::Undo).unwrap();
        assert!(f.draft.editor().document().body().is_empty());
        assert_eq!(f.draft.editor().undo_depth(), 0);
    }

    #[test]
    fn join_form_rejects_wrong_side_duplicate_destination_and_stale_synthetic_pair_before_mutation()
    {
        let mut f = Fixture::new();
        let mut owner = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut ready = publish_join(&f, &mut owner);
        let choices = owner
            .join_form_choices(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                &ready.dataset,
            )
            .unwrap();
        let [a, b] = choices.columns();
        let correct = [(a[0].column().clone(), b[0].column().clone())];
        let wrong = [(b[0].column().clone(), a[0].column().clone())];
        let duplicate = [correct[0].clone(), correct[0].clone()];
        let prepare = |owner: &NativeSortSchemaAttachment,
                       ready: &ReadyJoin,
                       pairs: &[(ColumnRef, ColumnRef)],
                       destinations: [&Id; 2]| {
            owner.prepare_join_form(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                JoinFormSelection {
                    dataset: &ready.dataset,
                    ordered_pairs: pairs,
                    destinations,
                },
            )
        };
        let targets = [&f.matched, &f.unmatched];
        assert_eq!(
            prepare(&owner, &ready, &wrong, targets).err(),
            Some(JoinApplyIssue::Draft(DraftIssue::Provider(
                crate::workflow::column_identity::ColumnIdentityError::StaleSchema
            )))
        );
        assert_eq!(
            prepare(&owner, &ready, &duplicate, targets).err(),
            Some(JoinApplyIssue::Draft(DraftIssue::DuplicateKey))
        );
        assert_eq!(
            prepare(&owner, &ready, &correct, [&f.matched, &f.matched]).err(),
            Some(JoinApplyIssue::Draft(DraftIssue::Provider(
                crate::workflow::column_identity::ColumnIdentityError::DestinationCollision
            )))
        );
        let prepared = prepare(&owner, &ready, &correct, targets).unwrap();
        let alias = owner
            .join_source_lease(&f.draft, &f.session, &ready.visit)
            .unwrap();
        assert_eq!(
            owner
                .publish_join_form(
                    &f.draft,
                    &f.session,
                    &mut ready.visit,
                    &alias,
                    &ready.dataset,
                    &prepared,
                )
                .err(),
            Some(JoinApplyIssue::Authority(MetadataError::ForeignSession))
        );

        // Replacement is a genuine new pair, not a silent empty preview.
        let replacement = owner
            .publish_synthetic_join_inputs(
                &f.draft,
                &f.session,
                &mut ready.visit,
                &ready.lease,
                [vec![], vec![]],
            )
            .unwrap();
        assert_eq!(
            owner
                .publish_join_form(
                    &f.draft,
                    &f.session,
                    &mut ready.visit,
                    &ready.lease,
                    &replacement,
                    &prepared,
                )
                .err(),
            Some(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset))
        );
        assert_eq!(
            owner
                .join_form_choices(
                    &f.draft,
                    &f.session,
                    &ready.visit,
                    &ready.lease,
                    &ready.dataset,
                )
                .err(),
            Some(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset))
        );
        // A fresh metadata-only visit must not acquire a synthetic dataset
        // from an old receipt, even when its definitions and labels match.
        let fresh = owner
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let fresh_lease = owner
            .join_source_lease(&f.draft, &f.session, &fresh)
            .unwrap();
        assert_eq!(
            owner
                .join_form_choices(&f.draft, &f.session, &fresh, &fresh_lease, &replacement,)
                .err(),
            Some(JoinApplyIssue::Dataset(JoinDatasetError::StaleDataset))
        );
        assert!(owner.revoke_join_visit(&fresh));
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn join_input_draft_explicit_typed_values_order_and_actual_publication_not_fake_rows() {
        use JoinInputSide::{Left, Right};
        let mut f = Fixture::new();
        let mut owner = f.install_columns(
            vec![column("Key"), typed("Nullable", Scalar::Boolean, true)],
            vec![column("Key"), typed("Due", Scalar::Date, false)],
        );
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut visit = owner
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = owner
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let allocation = owner.authority.issuer.next_allocation;
        let mut input = owner
            .begin_join_input_draft(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        assert_eq!(input.sources(), f.sources());
        assert!(input.rows(Left).is_empty() && input.rows(Right).is_empty());
        assert_eq!(
            input.first_incomplete(),
            Some(JoinInputIncomplete::EmptySideUnconfirmed(Left))
        );
        assert_eq!(
            owner
                .publish_join_input_draft(&f.draft, &f.session, &mut visit, &lease, &input)
                .err(),
            Some(JoinInputDraftError::Incomplete)
        );
        assert_eq!(owner.authority.issuer.next_allocation, allocation);

        let l = input
            .columns(Left)
            .iter()
            .map(|column| column.id().clone())
            .collect::<Vec<_>>();
        let r = input
            .columns(Right)
            .iter()
            .map(|column| column.id().clone())
            .collect::<Vec<_>>();
        assert_ne!(l[0], r[0]);
        let first = input.add_row(Left).unwrap();
        let second = input.add_row(Left).unwrap();
        let right = input.add_row(Right).unwrap();
        assert_ne!(first, second);
        assert_ne!(first, right);
        assert_eq!(
            input.first_incomplete(),
            Some(JoinInputIncomplete::Cell {
                side: Left,
                row: first.clone(),
                column: l[0].clone(),
            })
        );
        assert_eq!(
            input.set_cell(Left, &first, &l[0], Some(SyntheticJoinCell::Boolean(false))),
            Err(JoinInputDraftError::Dataset(JoinDatasetError::InvalidCell))
        );
        assert_eq!(
            input.set_cell(Left, &first, &r[0], Some(text("wrong column"))),
            Err(JoinInputDraftError::UnknownColumn)
        );
        assert_eq!(
            input.set_cell(Left, &right, &l[0], Some(text("wrong row"))),
            Err(JoinInputDraftError::UnknownRow)
        );
        assert!(input.rows(Left)[0].cells()[0].1.is_none());
        // Explicit empty Text is a valid value and explicitly selected Null
        // is distinct from unset for the nullable column.
        input.set_cell(Left, &first, &l[0], Some(text(""))).unwrap();
        input
            .set_cell(Left, &first, &l[1], Some(SyntheticJoinCell::Null))
            .unwrap();
        input
            .set_cell(Left, &second, &l[0], Some(text("second")))
            .unwrap();
        input
            .set_cell(Left, &second, &l[1], Some(SyntheticJoinCell::Boolean(true)))
            .unwrap();
        input
            .set_cell(Right, &right, &r[0], Some(text("")))
            .unwrap();
        let date = crate::Date::from_wire("2026-12-22").unwrap();
        input
            .set_cell(Right, &right, &r[1], Some(SyntheticJoinCell::Date(date)))
            .unwrap();
        assert!(input.first_incomplete().is_none());
        input.set_cell(Left, &first, &l[1], None).unwrap();
        assert_eq!(
            input.first_incomplete(),
            Some(JoinInputIncomplete::Cell {
                side: Left,
                row: first.clone(),
                column: l[1].clone(),
            })
        );
        input
            .set_cell(Left, &first, &l[1], Some(SyntheticJoinCell::Null))
            .unwrap();
        input.move_row_before(Left, &second, Some(&first)).unwrap();
        assert_eq!(input.rows(Left)[0].token(), &second);
        assert_eq!(input.rows(Left)[1].token(), &first);
        assert_eq!(input.rows(Left)[1].cells()[0].1, Some(text("")));
        assert_eq!(owner.authority.issuer.next_allocation, allocation);

        // Delivery occurs only now, from explicitly complete in-memory rows.
        let dataset = owner
            .publish_join_input_draft(&f.draft, &f.session, &mut visit, &lease, &input)
            .unwrap();
        let ids = owner
            .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap();
        assert_eq!((ids[0].1.len(), ids[1].1.len()), (2, 1));
        assert_ne!(ids[0].1[0], ids[0].1[1]);
        assert_ne!(ids[0].1[1], ids[1].1[0]);
        // Exactly two real snapshot revisions and three real rows issued.
        assert_eq!(owner.authority.issuer.next_allocation, allocation + 5);
        let unmatched_id = ids[0].1[0].as_str().to_owned();
        assert_eq!(
            owner
                .publish_join_input_draft(&f.draft, &f.session, &mut visit, &lease, &input)
                .err(),
            Some(JoinInputDraftError::StaleDraft)
        );
        // The real typed form can use this actual dataset immediately.
        let choices = owner
            .join_form_choices(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap();
        let [a, b] = choices.columns();
        let pairs = [(a[0].column().clone(), b[0].column().clone())];
        let prepared = owner
            .prepare_join_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                JoinFormSelection {
                    dataset: &dataset,
                    ordered_pairs: &pairs,
                    destinations: [&f.matched, &f.unmatched],
                },
            )
            .unwrap();
        let result = owner
            .publish_join_form(
                &f.draft, &f.session, &mut visit, &lease, &dataset, &prepared,
            )
            .unwrap();
        let result = owner
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &result)
            .unwrap();
        assert_eq!(
            result.matched().rows()[0].cells(),
            [
                text(""),
                SyntheticJoinCell::Null,
                SyntheticJoinCell::Date(date),
            ]
        );
        assert_eq!(
            result.unmatched().rows()[0].cells(),
            [text("left"), text(&unmatched_id), text("no_match"),]
        );
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn join_input_draft_cancel_replacement_stale_alias_and_explicit_empty_intent() {
        use JoinInputSide::{Left, Right};
        let mut f = Fixture::new();
        let mut owner = f.install_columns(
            vec![column("Key"), column("Left detail")],
            vec![column("Right key"), column("Right detail")],
        );
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut ready = publish_join(&f, &mut owner);
        let old_schema = owner
            .synthetic_join_result(
                &f.draft,
                &f.session,
                &ready.visit,
                &ready.lease,
                &ready.dataset,
                &ready.result,
            )
            .unwrap()
            .matched()
            .schema()
            .id()
            .clone();
        let mut cancelled = owner
            .begin_join_input_draft(&f.draft, &f.session, &ready.visit, &ready.lease)
            .unwrap();
        let row = cancelled.add_row(Left).unwrap();
        cancelled.remove_row(Left, &row).unwrap();
        assert_eq!(
            cancelled.first_incomplete(),
            Some(JoinInputIncomplete::EmptySideUnconfirmed(Left))
        );
        // Cancel/drop has no effect on prior actual dataset/result.
        drop(cancelled);
        assert_eq!(
            owner
                .synthetic_join_result(
                    &f.draft,
                    &f.session,
                    &ready.visit,
                    &ready.lease,
                    &ready.dataset,
                    &ready.result,
                )
                .unwrap()
                .matched()
                .schema()
                .id(),
            &old_schema
        );

        let mut first = owner
            .begin_join_input_draft(&f.draft, &f.session, &ready.visit, &ready.lease)
            .unwrap();
        let mut second = owner
            .begin_join_input_draft(&f.draft, &f.session, &ready.visit, &ready.lease)
            .unwrap();
        let token = first.add_row(Left).unwrap();
        assert_eq!(
            first.confirm_empty(Left),
            Err(JoinInputDraftError::NotEmpty)
        );
        assert_eq!(
            second.remove_row(Left, &token),
            Err(JoinInputDraftError::UnknownRow)
        );
        first.remove_row(Left, &token).unwrap();
        first.confirm_empty(Left).unwrap();
        first.confirm_empty(Right).unwrap();
        second.confirm_empty(Left).unwrap();
        second.confirm_empty(Right).unwrap();
        let alias = owner
            .join_source_lease(&f.draft, &f.session, &ready.visit)
            .unwrap();
        assert_eq!(
            owner
                .publish_join_input_draft(&f.draft, &f.session, &mut ready.visit, &alias, &first)
                .err(),
            Some(JoinInputDraftError::Authority(
                MetadataError::ForeignSession
            ))
        );
        let dataset = owner
            .publish_join_input_draft(&f.draft, &f.session, &mut ready.visit, &ready.lease, &first)
            .unwrap();
        let ids = owner
            .synthetic_join_source_ids(&f.draft, &f.session, &ready.visit, &ready.lease, &dataset)
            .unwrap();
        assert!(ids[0].1.is_empty() && ids[1].1.is_empty());
        let allocation = owner.authority.issuer.next_allocation;
        assert_eq!(
            owner
                .publish_join_input_draft(
                    &f.draft,
                    &f.session,
                    &mut ready.visit,
                    &ready.lease,
                    &second
                )
                .err(),
            Some(JoinInputDraftError::StaleDraft)
        );
        let mut held = owner
            .begin_join_input_draft(&f.draft, &f.session, &ready.visit, &ready.lease)
            .unwrap();
        held.confirm_empty(Left).unwrap();
        held.confirm_empty(Right).unwrap();
        let document = f.draft.editor().document();
        let right = owner
            .describe_schema(document, &f.session, &f.right)
            .unwrap();
        let change = SchemaChange::Replace {
            expected: right.revision().clone(),
            columns: vec![
                ColumnChange::Keep {
                    id: right.columns()[0].id().clone(),
                    spec: column("Renamed key"),
                },
                ColumnChange::Keep {
                    id: right.columns()[1].id().clone(),
                    spec: column("Right detail"),
                },
            ],
        };
        owner
            .change_described_schema(document, &f.session, &f.right, change)
            .unwrap();
        let after_schema = owner.authority.issuer.next_allocation;
        assert!(after_schema > allocation);
        assert_eq!(
            owner
                .publish_join_input_draft(
                    &f.draft,
                    &f.session,
                    &mut ready.visit,
                    &ready.lease,
                    &held
                )
                .err(),
            Some(JoinInputDraftError::Authority(
                MetadataError::ForeignSession
            ))
        );
        assert_eq!(owner.authority.issuer.next_allocation, after_schema);
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
    }

    #[test]
    fn join_input_draft_capacity_refuses_without_changing_typed_draft_values() {
        use JoinInputSide::{Left, Right};
        let mut f = Fixture::new();
        let mut owner = f.install();
        let visit = owner
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = owner
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let mut input = owner
            .begin_join_input_draft(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        let allocation = owner.authority.issuer.next_allocation;
        let column = input.columns(Left)[0].id().clone();
        let rows = (0..256)
            .map(|_| input.add_row(Left).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            input.add_row(Left).err(),
            Some(JoinInputDraftError::Capacity)
        );
        assert_eq!(input.rows(Left).len(), 256);
        let limit = "Đ".repeat(4096);
        for token in rows.iter().take(8) {
            input
                .set_cell(Left, token, &column, Some(text(&limit)))
                .unwrap();
        }
        assert_eq!(
            input.set_cell(Left, &rows[8], &column, Some(text("extra byte"))),
            Err(JoinInputDraftError::Capacity)
        );
        assert_eq!(
            input.set_cell(Left, &rows[0], &column, Some(text(&"Đ".repeat(4097)))),
            Err(JoinInputDraftError::Dataset(JoinDatasetError::Capacity))
        );
        assert_eq!(input.rows(Left)[0].cells()[0].1, Some(text(&limit)));
        assert!(input.rows(Left)[8].cells()[0].1.is_none());
        input.remove_row(Left, &rows[0]).unwrap();
        input
            .set_cell(Left, &rows[8], &column, Some(text("now fits")))
            .unwrap();
        assert_eq!(input.rows(Left)[7].cells()[0].1, Some(text("now fits")));
        input.confirm_empty(Right).unwrap();
        assert_eq!(owner.authority.issuer.next_allocation, allocation);
    }

    #[test]
    fn join_native_form_sdk_row_entry_to_authored_wire_cold_readonly_and_one_undo() {
        use crate::workflow::{decode, OpenedWorkflow};
        use crate::Command;
        use JoinInputSide::{Left, Right};

        let mut f = Fixture::new();
        let mut owner = f.install();
        let slot = join_slot(&f);
        let before = f.draft.to_bytes().unwrap();
        let history = f.draft.editor().history_state();
        let mut visit = owner
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = owner
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        // Exact public host surface: no manually manufactured synthetic row
        // collections, raw Join key JSON, or pre-published result fixture.
        let mut input = owner
            .begin_join_input_draft(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        let payload = "Đơn hàng nội bộ";
        for side in [Left, Right] {
            let column_id = input.columns(side)[0].id().clone();
            let row = input.add_row(side).unwrap();
            input
                .set_cell(side, &row, &column_id, Some(text(payload)))
                .unwrap();
        }
        let dataset = owner
            .publish_join_input_draft(&f.draft, &f.session, &mut visit, &lease, &input)
            .unwrap();
        let choices = owner
            .join_form_choices(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap();
        let [left, right] = choices.columns();
        let pair = [(left[0].column().clone(), right[0].column().clone())];
        let prepared = owner
            .prepare_join_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                JoinFormSelection {
                    dataset: &dataset,
                    ordered_pairs: &pair,
                    destinations: [&f.matched, &f.unmatched],
                },
            )
            .unwrap();
        let publication = owner
            .publish_join_form(
                &f.draft, &f.session, &mut visit, &lease, &dataset, &prepared,
            )
            .unwrap();
        let current = owner
            .synthetic_join_result(&f.draft, &f.session, &visit, &lease, &dataset, &publication)
            .unwrap();
        assert_eq!(current.matched().rows()[0].cells(), [text(payload)]);
        assert!(current.unmatched().rows().is_empty());
        let row_id = current.matched().rows()[0].id().as_str().to_owned();
        let staged = owner
            .stage_join_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                JoinFormStage {
                    slot: slot.clone(),
                    node_id: id("join_authored_from_row_entry"),
                    dataset: &dataset,
                    prepared: &prepared,
                    publication: &publication,
                },
            )
            .unwrap();
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert_eq!(f.draft.editor().history_state(), history);
        owner
            .apply_join_insertion(
                &mut f.draft,
                &f.session,
                &visit,
                &lease,
                JoinInsertionApply {
                    dataset: &dataset,
                    publication: &publication,
                    expected_slot: &slot,
                    staged,
                },
            )
            .unwrap();
        let bytes = f.draft.to_bytes().unwrap();
        let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let step = &document["body"][0];
        assert_eq!(step["action"], "data.join");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["keys"]["value"]["value"],
            serde_json::json!([
                {"type":"Record","value":{
                    "left":pair[0].0.tagged_record(),"right":pair[0].1.tagged_record(),
                }},
            ])
        );
        assert_eq!(
            step["outputs"],
            serde_json::json!({
                "table":f.matched.as_str(), "unmatched":f.unmatched.as_str(),
            })
        );
        let wire = std::str::from_utf8(&bytes).unwrap();
        assert!(!wire.contains(payload) && !wire.contains(&row_id));
        let OpenedWorkflow::ReadOnly(cold) = decode(&bytes).unwrap() else {
            panic!("no persistent synthetic data or live proof can be recovered on cold Open");
        };
        assert_eq!(cold.original_bytes(), bytes);
        assert_eq!(f.draft.editor().undo_depth(), 1);
        f.draft.dispatch(Command::Undo).unwrap();
        assert_eq!(f.draft.editor().undo_depth(), 0);
        assert!(f.draft.editor().document().body().is_empty());
    }
    #[test]
    fn join_result_inspection_resolves_stable_output_cells_and_original_diagnostic_ids() {
        let mut f = Fixture::new();
        let before = f.draft.to_bytes().unwrap();
        let mut provider = f.install_columns(
            vec![column("Key"), typed("Flag", Scalar::Boolean, true)],
            vec![column("Key")],
        );
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let original_column = left.columns()[1].id().clone();
        let rows = [
            vec![
                row(left, vec![text("same"), SyntheticJoinCell::Boolean(true)]),
                row(
                    left,
                    vec![text("left secret"), SyntheticJoinCell::Boolean(false)],
                ),
            ],
            vec![
                row(right, vec![text("same")]),
                row(right, vec![text("right secret")]),
            ],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, rows)
            .unwrap();
        let receipt = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                SyntheticJoinRequest {
                    dataset: &dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &options,
                },
            )
            .unwrap();
        let source_ids = provider
            .synthetic_join_source_ids(&f.draft, &f.session, &visit, &lease, &dataset)
            .unwrap();
        let inspection = provider
            .synthetic_join_inspection(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .unwrap();
        let matched = inspection.result().matched();
        let diagnostics = inspection.result().unmatched();
        let matched_row = matched.rows()[0].id();
        let output_column = matched.schema().columns()[1].id();
        assert_eq!(
            matched.cell_by_id(matched_row, output_column),
            Some(&SyntheticJoinCell::Boolean(true))
        );
        assert_eq!(matched.cell_by_id(matched_row, &original_column), None);
        assert_eq!(matched.cell_by_id(source_ids[0].1[0], output_column), None);
        assert_eq!(
            diagnostics.cell_by_id(matched_row, diagnostics.schema().columns()[0].id()),
            None
        );
        assert!(inspection.diagnostic(matched_row).is_none());
        for (index, expected_side) in [JoinInputSide::Left, JoinInputSide::Right]
            .into_iter()
            .enumerate()
        {
            let diagnostic_row = diagnostics.rows()[index].id();
            let diagnostic = inspection.diagnostic(diagnostic_row).unwrap();
            assert_eq!(diagnostic.output_row(), diagnostic_row);
            assert!(std::ptr::eq(
                diagnostic.source_row(),
                source_ids[index].1[1]
            ));
            assert_eq!(diagnostic.source_table(), f.sources()[index]);
            assert_eq!(diagnostic.side(), expected_side);
            assert_eq!(diagnostic.reason(), "no_match");
        }
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert!(provider.revoke_join_visit(&visit));
        assert!(provider
            .synthetic_join_inspection(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .is_err());
    }
    #[test]
    fn native_join_grid_projection_preserves_actual_output_id_selection_and_refuses_drift() {
        use JoinProjectionSelectionError as E;
        let mut f = Fixture::new();
        let before = f.draft.to_bytes().unwrap();
        let mut provider = f.install_columns(
            vec![column("Key"), typed("Flag", Scalar::Boolean, true)],
            vec![column("Key")],
        );
        let mut visit = provider
            .begin_join_visit(&f.draft, &f.session, f.sources())
            .unwrap();
        let lease = provider
            .join_source_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let options = staged_options(&f, &provider, &visit, &lease);
        let doc = f.draft.editor().document();
        let left = provider.describe_schema(doc, &f.session, &f.left).unwrap();
        let right = provider.describe_schema(doc, &f.session, &f.right).unwrap();
        let rows = [
            vec![
                row(left, vec![text("one"), SyntheticJoinCell::Boolean(true)]),
                row(left, vec![text("two"), SyntheticJoinCell::Null]),
                row(
                    left,
                    vec![text("unmatched"), SyntheticJoinCell::Boolean(false)],
                ),
            ],
            vec![row(right, vec![text("two")]), row(right, vec![text("one")])],
        ];
        let dataset = provider
            .publish_synthetic_join_inputs(&f.draft, &f.session, &mut visit, &lease, rows)
            .unwrap();
        let receipt = provider
            .publish_synthetic_join_result(
                &f.draft,
                &f.session,
                &mut visit,
                &lease,
                SyntheticJoinRequest {
                    dataset: &dataset,
                    destinations: [&f.matched, &f.unmatched],
                    options: &options,
                },
            )
            .unwrap();
        let inspection = provider
            .synthetic_join_inspection(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .unwrap();
        let matched = inspection.result().matched();
        let unmatched = inspection.result().unmatched();
        let [a, b] = matched.rows() else {
            panic!("actual matched pair");
        };
        let [key, flag] = matched.schema().columns() else {
            panic!("actual schema");
        };
        let project = inspection
            .project(
                JoinResultSide::Matched,
                &[b.id(), a.id()],
                &[flag.id(), key.id()],
            )
            .unwrap();
        assert_eq!(project.destination(), &f.matched);
        assert_eq!(project.schema().id(), matched.schema().id());
        assert_eq!(project.side(), JoinResultSide::Matched);
        assert!(std::ptr::eq(project.rows()[0], b.id()));
        assert!(std::ptr::eq(project.columns()[0], flag));
        assert_eq!(
            project.cell(b.id(), flag.id()),
            Some(&SyntheticJoinCell::Null)
        );
        assert_eq!(project.cell(a.id(), key.id()), Some(&text("one")));
        let subset = inspection
            .project(JoinResultSide::Matched, &[a.id()], &[flag.id()])
            .unwrap();
        assert_eq!(subset.cell(a.id(), key.id()), None);
        assert_eq!(subset.cell(b.id(), flag.id()), None);
        assert_eq!(
            inspection
                .project(JoinResultSide::Matched, &[a.id(), a.id()], &[key.id()])
                .err(),
            Some(E::DuplicateRow)
        );
        assert_eq!(
            inspection
                .project(JoinResultSide::Matched, &[a.id()], &[key.id(), key.id()])
                .err(),
            Some(E::DuplicateColumn)
        );
        assert_eq!(
            inspection
                .project(
                    JoinResultSide::Matched,
                    &[unmatched.rows()[0].id()],
                    &[key.id()]
                )
                .err(),
            Some(E::InvalidRow)
        );
        assert_eq!(
            inspection
                .project(
                    JoinResultSide::Matched,
                    &[a.id()],
                    &[unmatched.schema().columns()[0].id()]
                )
                .err(),
            Some(E::InvalidColumn)
        );
        let empty = inspection
            .project(JoinResultSide::Matched, &[], &[key.id()])
            .unwrap();
        assert!(empty.rows().is_empty());
        let diagnostic_row = unmatched.rows()[0].id();
        let diagnostic_columns: Vec<_> = unmatched
            .schema()
            .columns()
            .iter()
            .map(|column| column.id())
            .collect();
        let diagnostics = inspection
            .project(
                JoinResultSide::Unmatched,
                &[diagnostic_row],
                &diagnostic_columns,
            )
            .unwrap();
        assert_eq!(diagnostics.columns().len(), 3);
        assert_eq!(
            diagnostics.cell(diagnostic_row, diagnostic_columns[2]),
            Some(&text("no_match"))
        );
        assert_eq!(
            inspection.diagnostic(diagnostic_row).unwrap().side(),
            JoinInputSide::Left
        );
        assert_eq!(f.draft.to_bytes().unwrap(), before);
        assert!(provider.revoke_join_visit(&visit));
        assert!(provider
            .synthetic_join_inspection(&f.draft, &f.session, &visit, &lease, &dataset, &receipt)
            .is_err());
    }
}
