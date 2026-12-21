use std::rc::Rc;

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            ColumnChange, ColumnSpec, MetadataError, SchemaChange, SchemaChangeOutcome,
        },
        SortDirection, SortKey,
    },
    decode,
    sort_binding::{build_sort_literal, sort_authoring_fields, SortInsertIssue, SortInsertion},
    OpenedWorkflow, ReadOnlyReason, WorkflowDraft,
};
use lensweft_editor::{
    Command, EditorSession, Id, InsertionSlot, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Installed sort",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("work"),
                7,
                vec![],
                [
                    ("input", Scalar::DataTable, Scope::Input),
                    ("other", Scalar::DataTable, Scope::Input),
                    ("output", Scalar::DataTable, Scope::Output),
                    ("record", Scalar::Record, Scope::Input),
                ]
                .into_iter()
                .map(|(id_value, ty, scope)| Variable {
                    id: id(id_value),
                    name: "Same display".into(),
                    ty,
                    scope,
                })
                .collect(),
            )
            .unwrap(),
        ),
    )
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
fn native_define_is_a_live_draft_transaction_not_raw_metadata() {
    fn assert_send<T: Send>() {}
    // Keep ordinary workflow Open transferable; only native owner/visit state
    // is held in the app's single-threaded attachment.
    assert_send::<WorkflowDraft>();
    let mut current = draft();
    let session = Rc::new(());
    let table = id("input");
    let before = current.to_bytes().unwrap();
    let history = current.editor().history_state();
    let stage = |draft: &WorkflowDraft| {
        draft
            .stage_native_sort_define(&session, &table, vec![column("Title")])
            .unwrap()
    };
    let earlier = stage(&current);
    let parallel = stage(&current);

    assert_eq!(
        current
            .stage_native_sort_define(&session, &id("output"), vec![column("Title")])
            .err(),
        Some(MetadataError::InvalidTable)
    );
    assert_eq!(
        current
            .stage_native_sort_define(&session, &id("record"), vec![column("Title")])
            .err(),
        Some(MetadataError::InvalidTable)
    );
    assert_eq!(
        current
            .stage_native_sort_define(&session, &table, vec![column(" ")])
            .err(),
        Some(MetadataError::InvalidColumns)
    );
    assert_eq!(
        current
            .apply_native_sort_define(&Rc::new(()), stage(&current))
            .err(),
        Some(MetadataError::ForeignSession)
    );
    let OpenedWorkflow::Editable(mut same_wire) = decode(&before).unwrap() else {
        panic!("fixture must be editable");
    };
    assert_eq!(
        same_wire
            .apply_native_sort_define(&session, stage(&current))
            .err(),
        Some(MetadataError::ForeignDocument)
    );

    let (mut attached, accepted) = current.apply_native_sort_define(&session, earlier).unwrap();
    let SchemaChangeOutcome::Defined { schema, revision } = accepted else {
        panic!("needs real Define outcome");
    };
    let description = attached
        .schema(current.editor().document(), &session, &table)
        .unwrap();
    assert_eq!(
        (description.id(), description.revision()),
        (&schema, &revision)
    );
    assert_eq!(description.columns().len(), 1);
    let issued = description.columns()[0].id().clone();
    let first = attached
        .begin_sort_visit(current.editor().document(), &session)
        .unwrap();
    let first_lease = attached
        .sort_lease(current.editor().document(), &session, &first, &table)
        .unwrap();
    let first_key = attached
        .authenticated_schema(
            current.editor().document(),
            &session,
            &first,
            &table,
            &first_lease,
        )
        .unwrap()
        .text_column_choices()
        .unwrap()[0]
        .reference()
        .clone();
    let second = attached
        .begin_sort_visit(current.editor().document(), &session)
        .unwrap();
    let second_lease = attached
        .sort_lease(current.editor().document(), &session, &second, &table)
        .unwrap();
    assert!(!attached.revoke_sort_visit(&first));
    assert_eq!(
        attached
            .authenticated_schema(
                current.editor().document(),
                &session,
                &first,
                &table,
                &first_lease
            )
            .err(),
        Some(MetadataError::ForeignSession)
    );
    assert!(
        attached
            .authenticated_schema(
                current.editor().document(),
                &session,
                &second,
                &table,
                &second_lease
            )
            .unwrap()
            .text_column_choices()
            .unwrap()[0]
            .reference()
            == &first_key
    );
    assert_eq!(
        attached
            .schema(current.editor().document(), &session, &table)
            .unwrap()
            .columns()[0]
            .id(),
        &issued
    );
    assert_eq!(
        current
            .stage_native_sort_define(&session, &id("other"), vec![column("Other")])
            .err(),
        Some(MetadataError::SchemaAlreadyRegistered)
    );

    // Retained dead visitors/leases do not keep ownership alive after close,
    // and a competing old Define receipt never reclaims the vacancy.
    drop(attached);
    assert_eq!(
        current.apply_native_sort_define(&session, parallel).err(),
        Some(MetadataError::StaleSchema)
    );
    let (fresh, _) = current
        .apply_native_sort_define(&session, stage(&current))
        .unwrap();
    assert_ne!(
        fresh
            .schema(current.editor().document(), &session, &table)
            .unwrap()
            .columns()[0]
            .id(),
        &issued
    );
    assert!(fresh
        .authenticated_schema(
            current.editor().document(),
            &session,
            &second,
            &table,
            &second_lease
        )
        .is_err());
    assert_eq!(current.to_bytes().unwrap(), before);
    assert_eq!(current.editor().history_state(), history);
    assert_eq!(current.editor().undo_depth(), 0);
}

#[test]
fn installed_sort_uses_original_issuer_for_changes_and_retires_on_apply_undo() {
    let mut current = draft();
    let table = id("input");
    let output = id("output");
    let session = Rc::new(());
    let stage = |draft: &WorkflowDraft| {
        draft
            .stage_native_sort_define(&session, &table, vec![column("Title")])
            .unwrap()
    };
    let pending = stage(&current);
    let (mut attached, first) = current
        .apply_native_sort_define(&session, stage(&current))
        .unwrap();
    let SchemaChangeOutcome::Defined { schema, revision } = first else {
        panic!("must Define once");
    };
    let document = current.editor().document();
    let column_id = attached
        .schema(document, &session, &table)
        .unwrap()
        .columns()[0]
        .id()
        .clone();
    let before_change_visit = attached.begin_sort_visit(document, &session).unwrap();
    let before_change_lease = attached
        .sort_lease(document, &session, &before_change_visit, &table)
        .unwrap();
    let original = attached
        .change_schema(
            document,
            &session,
            &table,
            SchemaChange::Replace {
                expected: revision.clone(),
                columns: vec![ColumnChange::Keep {
                    id: column_id.clone(),
                    spec: column("Title"),
                }],
            },
        )
        .unwrap();
    assert!(matches!(original, SchemaChangeOutcome::Unchanged { .. }));
    assert!(attached
        .authenticated_schema(
            document,
            &session,
            &before_change_visit,
            &table,
            &before_change_lease
        )
        .is_ok());

    let changed = attached
        .change_schema(
            document,
            &session,
            &table,
            SchemaChange::Replace {
                expected: revision,
                columns: vec![ColumnChange::Keep {
                    id: column_id.clone(),
                    spec: column("Renamed"),
                }],
            },
        )
        .unwrap();
    let SchemaChangeOutcome::Changed {
        schema: changed_schema,
        ..
    } = changed
    else {
        panic!("must advance the schema");
    };
    assert_eq!(changed_schema, schema);
    assert_eq!(
        attached
            .schema(document, &session, &table)
            .unwrap()
            .columns()[0]
            .id(),
        &column_id
    );
    assert!(attached
        .authenticated_schema(
            document,
            &session,
            &before_change_visit,
            &table,
            &before_change_lease
        )
        .is_err());

    let visit = attached.begin_sort_visit(document, &session).unwrap();
    let lease = attached
        .sort_lease(document, &session, &visit, &table)
        .unwrap();
    let literal = {
        let proof = attached
            .authenticated_schema(document, &session, &visit, &table, &lease)
            .unwrap();
        let choices = proof.text_column_choices().unwrap();
        assert_eq!(choices[0].caption(), "Renamed");
        build_sort_literal(
            document,
            &table,
            &proof,
            &[SortKey {
                column: choices[0].reference().clone(),
                direction: SortDirection::Desc,
            }],
        )
        .unwrap()
    };
    let request = |revision| SortInsertion {
        slot: InsertionSlot {
            workflow: id("work"),
            revision,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("step"),
        fields: sort_authoring_fields().unwrap(),
        source: &table,
        destination: &output,
        literal: &literal,
    };
    attached
        .apply_sort(&mut current, request(7), &session, &visit, &lease)
        .unwrap();
    assert_eq!(current.editor().undo_depth(), 1);
    let wire = current.to_bytes().unwrap();
    let OpenedWorkflow::ReadOnly(cold) = decode(&wire).unwrap() else {
        panic!("persisted Sort metadata must never mint a new attached issuer");
    };
    assert_eq!(
        cold.reason(),
        &ReadOnlyReason::UnsupportedV1("Sort requires live provider")
    );
    assert_eq!(cold.original_bytes(), wire);
    current.dispatch(Command::Undo).unwrap();
    assert!(current.editor().document().body().is_empty());
    assert_eq!(current.editor().undo_depth(), 0);
    assert_eq!(
        attached.apply_sort(&mut current, request(9), &session, &visit, &lease),
        Err(SortInsertIssue::Authority(MetadataError::ForeignSession))
    );
    assert_eq!(
        current.apply_native_sort_define(&session, pending).err(),
        Some(MetadataError::ForeignDocument)
    );
    assert_eq!(current.editor().document().revision(), 9);
}

#[test]
fn sibling_schema_changes_share_one_issuer_but_do_not_admit_sort() {
    let mut current = draft();
    let session = Rc::new(());
    let origin = id("input");
    let sibling = id("other");
    let output = id("output");
    let before = current.to_bytes().unwrap();
    let history = current.editor().history_state();
    let define = current
        .stage_native_sort_define(&session, &origin, vec![column("Origin")])
        .unwrap();
    let (mut attached, _) = current.apply_native_sort_define(&session, define).unwrap();
    let doc = current.editor().document();
    let origin_column = attached.schema(doc, &session, &origin).unwrap().columns()[0]
        .id()
        .clone();

    let old = attached.begin_sort_visit(doc, &session).unwrap();
    let old_lease = attached.sort_lease(doc, &session, &old, &origin).unwrap();
    let SchemaChangeOutcome::Defined {
        schema: sibling_schema,
        revision,
    } = attached
        .change_described_schema(
            doc,
            &session,
            &sibling,
            SchemaChange::Define(vec![column("Sibling")]),
        )
        .expect("the installed publisher must define a declared sibling descriptively")
    else {
        panic!("expected first sibling Define");
    };
    let initial = attached.describe_schema(doc, &session, &sibling).unwrap();
    assert_eq!(initial.id(), &sibling_schema);
    let sibling_column = initial.columns()[0].id().clone();
    assert_ne!(sibling_column, origin_column);
    assert_eq!(
        attached.schema(doc, &session, &sibling).err(),
        Some(MetadataError::InvalidTable),
    );
    assert_eq!(
        attached
            .authenticated_schema(doc, &session, &old, &origin, &old_lease)
            .err(),
        Some(MetadataError::ForeignSession),
    );

    let visit = attached.begin_sort_visit(doc, &session).unwrap();
    let lease = attached.sort_lease(doc, &session, &visit, &origin).unwrap();
    assert_eq!(
        attached.sort_lease(doc, &session, &visit, &sibling).err(),
        Some(MetadataError::InvalidTable),
    );
    assert_eq!(
        attached
            .authenticated_schema(doc, &session, &visit, &sibling, &lease)
            .err(),
        Some(MetadataError::InvalidTable),
    );
    assert_eq!(
        attached.describe_schema(doc, &Rc::new(()), &sibling).err(),
        Some(MetadataError::ForeignSession),
    );
    let foreign = draft();
    let foreign_doc = foreign.editor().document();
    assert_eq!(
        attached
            .change_described_schema(
                foreign_doc,
                &session,
                &sibling,
                SchemaChange::Define(vec![column("Wrong draft")])
            )
            .err(),
        Some(MetadataError::ForeignDocument),
    );
    assert_eq!(
        attached
            .change_described_schema(
                doc,
                &session,
                &output,
                SchemaChange::Define(vec![column("Wrong role")])
            )
            .err(),
        Some(MetadataError::InvalidTable),
    );

    let replace = |caption: &str| SchemaChange::Replace {
        expected: revision.clone(),
        columns: vec![ColumnChange::Keep {
            id: sibling_column.clone(),
            spec: column(caption),
        }],
    };
    assert!(matches!(
        attached.change_described_schema(doc, &session, &sibling, replace("Sibling")),
        Ok(SchemaChangeOutcome::Unchanged { .. }),
    ));
    assert_eq!(
        attached
            .change_described_schema(doc, &session, &sibling, replace(" "))
            .err(),
        Some(MetadataError::InvalidColumns),
    );
    assert!(attached
        .authenticated_schema(doc, &session, &visit, &origin, &lease)
        .is_ok());
    let SchemaChangeOutcome::Changed {
        revision: changed_revision,
        ..
    } = attached
        .change_described_schema(doc, &session, &sibling, replace("Renamed sibling"))
        .unwrap()
    else {
        panic!("expected real sibling Replace");
    };
    let sibling_description = attached.describe_schema(doc, &session, &sibling).unwrap();
    assert_eq!(sibling_description.id(), &sibling_schema);
    assert_eq!(sibling_description.columns()[0].id(), &sibling_column);
    assert_eq!(
        sibling_description.columns()[0].spec().caption,
        "Renamed sibling"
    );
    assert_eq!(
        attached
            .authenticated_schema(doc, &session, &visit, &origin, &lease)
            .err(),
        Some(MetadataError::ForeignSession),
    );
    assert!(matches!(
        attached.change_described_schema(
            doc,
            &session,
            &sibling,
            SchemaChange::Retire {
                expected: changed_revision
            }
        ),
        Ok(SchemaChangeOutcome::Retired { .. }),
    ));
    assert_eq!(
        attached.describe_schema(doc, &session, &sibling).err(),
        Some(MetadataError::SchemaUnavailable),
    );
    assert_eq!(
        attached
            .describe_schema(doc, &session, &origin)
            .unwrap()
            .columns()[0]
            .id(),
        &origin_column
    );
    let current_visit = attached.begin_sort_visit(doc, &session).unwrap();
    let current_lease = attached
        .sort_lease(doc, &session, &current_visit, &origin)
        .unwrap();
    let literal = {
        let proof = attached
            .authenticated_schema(doc, &session, &current_visit, &origin, &current_lease)
            .unwrap();
        build_sort_literal(
            doc,
            &origin,
            &proof,
            &[SortKey {
                column: proof.text_column_choices().unwrap()[0].reference().clone(),
                direction: SortDirection::Asc,
            }],
        )
        .unwrap()
    };
    let request = SortInsertion {
        slot: InsertionSlot {
            workflow: id("work"),
            revision: 7,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("sibling_sort"),
        fields: sort_authoring_fields().unwrap(),
        literal: &literal,
        source: &sibling,
        destination: &output,
    };
    assert_eq!(
        attached.apply_sort(
            &mut current,
            request,
            &session,
            &current_visit,
            &current_lease
        ),
        Err(SortInsertIssue::Authority(MetadataError::InvalidTable)),
    );
    assert_eq!(current.to_bytes().unwrap(), before);
    assert_eq!(current.editor().history_state(), history);
    assert_eq!(current.editor().undo_depth(), 0);
}
