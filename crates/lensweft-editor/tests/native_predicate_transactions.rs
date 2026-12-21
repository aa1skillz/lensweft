//! Producer integration witnesses for the real sealed Filter/Validate boundary.
//! All documents, schema descriptions and bytes are synthetic and in memory.

use std::rc::Rc;

use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::{
                ColumnChange, ColumnSpec, MetadataError, NativePredicateOperation,
                NativeSortSchemaAttachment, PredicateApplyIssue, PredicateConsumerVisit,
                PredicateSchemaLease, PredicateStage, PredicateTargets, SchemaChange,
                StagedPredicate,
            },
            TextColumnChoice,
        },
        decode,
        predicate::{
            filter_authoring_fields, validate_authoring_fields, PredicateAdvice,
            PredicateColumnClause, PredicateFeedback, PredicateOperator,
        },
        DraftEditError, OpenedWorkflow, WorkflowDraft,
    },
    Action, Command, EditError, EditorSession, HistoryStateId, Id, InsertionSlot, Node, Scalar,
    Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

use NativePredicateOperation::{Filter, Validate};
use PredicateApplyIssue as Apply;

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

struct Fixture {
    draft: WorkflowDraft,
    session: Rc<()>,
    source: Id,
    valid: Id,
    errors: Id,
    read_only: Id,
}

impl Fixture {
    fn new() -> Self {
        let source = id("input_rows");
        let valid = id("retained_rows");
        let errors = id("error_rows");
        let read_only = id("sibling_input");
        let declarations = [
            (&source, Scalar::DataTable, Scope::Input),
            (&valid, Scalar::DataTable, Scope::Output),
            (&errors, Scalar::DataTable, Scope::Local),
            (&read_only, Scalar::DataTable, Scope::Input),
        ]
        .into_iter()
        .map(|(id, ty, scope)| Variable {
            id: id.clone(),
            name: "Same display name".into(),
            ty,
            scope,
        })
        .collect();
        let body = ["left_marker", "right_marker"].map(|marker| Node::Action {
            id: id(marker),
            action: Action::Log {
                message: marker.into(),
            },
        });
        let document = WorkflowDocument::with_variables(
            id("predicate_workflow"),
            7,
            body.to_vec(),
            declarations,
        )
        .unwrap();
        Self {
            draft: WorkflowDraft::new("Predicate authoring only", EditorSession::new(document)),
            session: Rc::new(()),
            source,
            valid,
            errors,
            read_only,
        }
    }

    fn gap(&self, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
        let current = self.draft.editor().document();
        InsertionSlot {
            workflow: current.id().clone(),
            revision: current.revision(),
            scope: vec![],
            left: left.map(id),
            right: right.map(id),
        }
    }

    fn middle(&self) -> InsertionSlot {
        self.gap(Some("left_marker"), Some("right_marker"))
    }

    fn alternate(&self) -> InsertionSlot {
        self.gap(None, Some("left_marker"))
    }

    fn install(&mut self) -> NativeSortSchemaAttachment {
        let spec = ColumnSpec {
            caption: "Same caption".into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let request = self
            .draft
            .stage_native_sort_define(
                &self.session,
                &self.source,
                vec![
                    spec.clone(),
                    spec.clone(),
                    ColumnSpec {
                        nullable: true,
                        ..spec
                    },
                ],
            )
            .unwrap();
        self.draft
            .apply_native_sort_define(&self.session, request)
            .unwrap()
            .0
    }
}

fn snapshot(draft: &WorkflowDraft) -> (Vec<u8>, HistoryStateId, usize) {
    (
        draft.to_bytes().unwrap(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
    )
}

fn graph(draft: &WorkflowDraft) -> Value {
    let mut workflow: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    workflow.as_object_mut().unwrap().remove("revision");
    workflow
}

fn assert_untouched(draft: &WorkflowDraft, before: &(Vec<u8>, HistoryStateId, usize)) {
    assert_eq!(&snapshot(draft), before);
}

fn cold_is_lossless(draft: &WorkflowDraft) {
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::ReadOnly(cold) = decode(&bytes).unwrap() else {
        panic!("a persisted predicate configuration may not claim live proof at cold Open");
    };
    assert_eq!(cold.original_bytes(), bytes);
}

fn assert_inserted_wire(
    draft: &WorkflowDraft,
    action: &str,
    node: &str,
    body_index: usize,
    source: &Id,
    predicate_field: &str,
    output: Value,
) {
    let bytes = draft.to_bytes().unwrap();
    let persisted: Value = serde_json::from_slice(&bytes).unwrap();
    let step = &persisted["body"][body_index];
    assert_eq!(step["kind"], "action");
    assert_eq!(step["action"], action);
    assert_eq!(step["version"], 1);
    assert_eq!(step["id"], node);
    assert_eq!(
        step["inputs"]["table"],
        json!({"kind":"variable","id":source.as_str()})
    );
    assert_eq!(step["outputs"], output);
    let predicate = &step["inputs"][predicate_field];
    assert_eq!(predicate["kind"], "literal");
    assert_eq!(predicate["value"]["type"], "JSON");
    let rules = predicate["value"]["value"]["all"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0]["op"], "starts_with");
    assert_eq!(rules[0]["text"], "  Bắc ");
    assert_eq!(rules[1]["op"], "contains");
    assert_eq!(rules[1]["text"], " South  ");
    for rule in rules {
        let column = rule["column"].as_object().unwrap();
        assert_eq!(column.len(), 5);
        assert_eq!(column["table_id"], source.as_str());
    }
    assert_ne!(
        rules[0]["column"]["column_id"],
        rules[1]["column"]["column_id"]
    );
    assert_eq!(
        lensweft_catalog::availability(action, Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
    cold_is_lossless(draft);
}

fn clauses<'a>(choices: &'a [TextColumnChoice<'_>]) -> [PredicateColumnClause<'a>; 2] {
    let [first, second] = choices else {
        panic!("two eligible Text columns")
    };
    assert_eq!(first.caption(), second.caption());
    [
        PredicateColumnClause {
            column: second.reference(),
            operator: PredicateOperator::StartsWith,
            text: "  Bắc ",
        },
        PredicateColumnClause {
            column: first.reference(),
            operator: PredicateOperator::Contains,
            text: " South  ",
        },
    ]
}

fn stage(
    f: &Fixture,
    attachment: &NativeSortSchemaAttachment,
    visit: &PredicateConsumerVisit,
    lease: &PredicateSchemaLease,
    slot: InsertionSlot,
    node_id: Id,
    targets: PredicateTargets<'_>,
) -> Result<StagedPredicate, Apply> {
    // These opaque keys come only from this genuine native operation's visit.
    let proof = attachment
        .predicate_schema(&f.draft, &f.session, visit, lease)
        .map_err(Apply::Authority)?;
    let choices = proof
        .text_column_choices()
        .expect("native Define issued two eligible Text choices");
    attachment.stage_predicate(
        &f.draft,
        &f.session,
        visit,
        lease,
        PredicateStage {
            slot,
            node_id,
            targets,
            clauses: &clauses(&choices),
        },
    )
}

fn filter_targets(destination: &Id) -> PredicateTargets<'_> {
    PredicateTargets::Filter {
        fields: filter_authoring_fields().unwrap(),
        destination,
    }
}

fn validate_targets<'a>(valid: &'a Id, errors: &'a Id) -> PredicateTargets<'a> {
    PredicateTargets::Validate {
        fields: validate_authoring_fields().unwrap(),
        destinations: [valid, errors],
    }
}

#[test]
fn native_filter_and_validate_each_stage_apply_exact_wire_and_undo_once() {
    for operation in [Filter, Validate] {
        let mut f = Fixture::new();
        let mut attachment = f.install();
        let slot = f.middle();
        let before = snapshot(&f.draft);
        let body_before = graph(&f.draft);
        let visit = attachment
            .begin_predicate_visit(&f.draft, &f.session, operation, &f.source)
            .unwrap();
        let lease = attachment
            .predicate_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let (targets, action, field, outputs) = match operation {
            Filter => (
                filter_targets(&f.valid),
                "data.filter",
                "condition",
                json!({"table": f.valid.as_str()}),
            ),
            Validate => (
                validate_targets(&f.valid, &f.errors),
                "data.validate",
                "schema",
                json!({"valid": f.valid.as_str(), "errors": f.errors.as_str()}),
            ),
        };
        let prepared = stage(
            &f,
            &attachment,
            &visit,
            &lease,
            slot.clone(),
            id("checked"),
            targets,
        )
        .unwrap();
        assert_untouched(&f.draft, &before);
        attachment
            .apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, prepared)
            .unwrap();
        assert_eq!(f.draft.editor().undo_depth(), before.2 + 1);
        assert_eq!(f.draft.editor().document().revision(), slot.revision + 1);
        assert_inserted_wire(&f.draft, action, "checked", 1, &f.source, field, outputs);
        let saved = snapshot(&f.draft);
        let mut generic_slot = f.middle();
        generic_slot.right = Some(id("checked"));
        let Node::Action { action: cloned, .. } = &f.draft.editor().document().body()[1] else {
            panic!("live predicate action");
        };
        let cloned = cloned.clone();
        assert_eq!(
            f.draft.dispatch(Command::InsertAction {
                slot: generic_slot,
                node_id: id("generic_copy"),
                action: cloned,
            }),
            Err(EditError::InvalidBinding),
        );
        assert_untouched(&f.draft, &saved);
        assert!(attachment
            .predicate_schema(&f.draft, &f.session, &visit, &lease)
            .is_err());
        f.draft.dispatch(Command::Undo).unwrap();
        assert_eq!(f.draft.editor().undo_depth(), before.2);
        assert_eq!(graph(&f.draft), body_before);
    }
}

#[test]
fn native_predicate_wrong_operation_writable_alias_and_live_target_swap_are_atomic() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.middle();
    let alternate = f.alternate();
    let before = snapshot(&f.draft);
    let visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Filter, &f.source)
        .unwrap();
    let lease = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    assert_eq!(
        stage(
            &f,
            &attachment,
            &visit,
            &lease,
            slot.clone(),
            id("wrong_operation"),
            validate_targets(&f.valid, &f.errors)
        )
        .err(),
        Some(Apply::OperationMismatch),
    );

    let prepared = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        slot.clone(),
        id("retarget"),
        filter_targets(&f.valid),
    )
    .unwrap();
    assert_eq!(
        attachment.apply_predicate(
            &mut f.draft,
            &f.session,
            &visit,
            &lease,
            &alternate,
            prepared
        ),
        Err(Apply::TargetChanged),
    );
    assert_untouched(&f.draft, &before);

    let duplicate = id("left_marker");
    let duplicate_stage = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        slot.clone(),
        duplicate.clone(),
        filter_targets(&f.valid),
    );
    let duplicate_apply = duplicate_stage.and_then(|prepared| {
        attachment.apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, prepared)
    });
    assert_eq!(
        duplicate_apply,
        Err(Apply::Edit(DraftEditError::Edit(EditError::DuplicateNode(
            duplicate
        )))),
    );
    assert_untouched(&f.draft, &before);

    let visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Validate, &f.source)
        .unwrap();
    let lease = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    for (outputs, advice) in [
        ([&f.valid, &f.valid], PredicateAdvice::ChooseDistinctOutputs),
        (
            [&f.valid, &f.read_only],
            PredicateAdvice::ChooseWritableTable,
        ),
    ] {
        assert_eq!(
            stage(
                &f,
                &attachment,
                &visit,
                &lease,
                slot.clone(),
                id("bad_output"),
                validate_targets(outputs[0], outputs[1])
            )
            .err(),
            Some(Apply::Binding(PredicateFeedback {
                advice,
                rule_number: None
            })),
        );
        assert_untouched(&f.draft, &before);
    }
}

#[test]
fn native_predicate_refuses_an_identical_foreign_draft_and_explicitly_revoked_visit() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.middle();
    let before = snapshot(&f.draft);
    let visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Filter, &f.source)
        .unwrap();
    let lease = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    let held = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        slot.clone(),
        id("checked"),
        filter_targets(&f.valid),
    )
    .unwrap();

    let mut foreign = Fixture::new().draft;
    // The IDs, revision, graph and entire wire match; object custody does not.
    assert_eq!(snapshot(&foreign), before);
    assert_eq!(
        attachment.apply_predicate(&mut foreign, &f.session, &visit, &lease, &slot, held),
        Err(Apply::Authority(MetadataError::ForeignDocument)),
    );
    assert_untouched(&foreign, &before);
    let held = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        slot.clone(),
        id("checked"),
        filter_targets(&f.valid),
    )
    .unwrap();
    assert!(attachment.revoke_predicate_visit(&visit));
    assert!(!attachment.revoke_predicate_visit(&visit));
    assert!(matches!(
        attachment.apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, held),
        Err(Apply::Authority(
            MetadataError::ForeignSession | MetadataError::StaleSchema
        )),
    ));
    assert_untouched(&f.draft, &before);
}

#[test]
fn native_validate_reacquires_changed_schema_without_reusing_a_staged_lease() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.middle();
    let before = snapshot(&f.draft);
    let old_visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Validate, &f.source)
        .unwrap();
    let old_lease = attachment
        .predicate_lease(&f.draft, &f.session, &old_visit)
        .unwrap();
    let prepared = stage(
        &f,
        &attachment,
        &old_visit,
        &old_lease,
        slot.clone(),
        id("old"),
        validate_targets(&f.valid, &f.errors),
    )
    .unwrap();

    let change = {
        let schema = attachment
            .schema(f.draft.editor().document(), &f.session, &f.source)
            .unwrap();
        SchemaChange::Replace {
            expected: schema.revision().clone(),
            columns: schema
                .columns()
                .iter()
                .rev()
                .map(|col| ColumnChange::Keep {
                    id: col.id().clone(),
                    spec: col.spec().clone(),
                })
                .collect(),
        }
    };
    attachment
        .change_schema(f.draft.editor().document(), &f.session, &f.source, change)
        .unwrap();
    assert!(attachment
        .predicate_schema(&f.draft, &f.session, &old_visit, &old_lease)
        .is_err());
    let visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Validate, &f.source)
        .unwrap();
    let lease = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    assert!(matches!(
        attachment.apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, prepared),
        Err(Apply::Authority(
            MetadataError::ForeignSession | MetadataError::StaleSchema
        )) | Err(Apply::Binding(PredicateFeedback {
            advice: PredicateAdvice::SourceUnavailable,
            ..
        })),
    ));
    assert_untouched(&f.draft, &before);

    let fresh = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        slot.clone(),
        id("fresh"),
        validate_targets(&f.valid, &f.errors),
    )
    .unwrap();
    attachment
        .apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, fresh)
        .unwrap();
    assert_eq!(f.draft.editor().undo_depth(), before.2 + 1);
    assert_inserted_wire(
        &f.draft,
        "data.validate",
        "fresh",
        1,
        &f.source,
        "schema",
        json!({"valid": f.valid.as_str(), "errors": f.errors.as_str()}),
    );
}

#[test]
fn native_predicate_refuses_same_visit_lease_substitution_and_wrong_session() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.middle();
    let before = snapshot(&f.draft);
    let visit = attachment
        .begin_predicate_visit(&f.draft, &f.session, Filter, &f.source)
        .unwrap();
    let lease = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    let fresh = attachment
        .predicate_lease(&f.draft, &f.session, &visit)
        .unwrap();
    let prepare = |f: &Fixture, id_text| {
        stage(
            f,
            &attachment,
            &visit,
            &lease,
            slot.clone(),
            id(id_text),
            filter_targets(&f.valid),
        )
    };
    let replaced = prepare(&f, "wrong_live_lease").unwrap();
    let wrong_session = prepare(&f, "wrong_live_session").unwrap();
    let correct = prepare(&f, "correct_original_receipt").unwrap();
    assert_eq!(
        attachment.apply_predicate(&mut f.draft, &f.session, &visit, &fresh, &slot, replaced),
        Err(Apply::Authority(MetadataError::ForeignSession)),
    );
    assert_untouched(&f.draft, &before);
    assert_eq!(
        attachment.apply_predicate(
            &mut f.draft,
            &Rc::new(()),
            &visit,
            &lease,
            &slot,
            wrong_session
        ),
        Err(Apply::Authority(MetadataError::ForeignSession)),
    );
    assert_untouched(&f.draft, &before);
    attachment
        .apply_predicate(&mut f.draft, &f.session, &visit, &lease, &slot, correct)
        .unwrap();
    assert_eq!(f.draft.editor().undo_depth(), before.2 + 1);
}
