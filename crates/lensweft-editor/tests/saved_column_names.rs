//! A saved table step keeps the names of its columns inside the column tokens
//! that every earlier version already stores byte for byte.
use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{ColumnChange, ColumnSpec, NativeSortSchemaAttachment, SchemaChange},
        saved, SortDirection, SortKey, MAX_SAVED_NAME_BYTES,
    },
    sort_binding::{build_sort_literal, saved_sort_keys, sort_authoring_fields, SortInsertion},
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{
    Action, EditorSession, Id, InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use std::rc::Rc;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn draft() -> WorkflowDraft {
    let variables = [
        ("orders", Scope::Input),
        ("first", Scope::Local),
        ("second", Scope::Output),
    ];
    let variables = variables
        .map(|(name, scope)| Variable {
            id: id(name),
            name: name.into(),
            ty: Scalar::DataTable,
            scope,
        })
        .into();
    let document = WorkflowDocument::with_variables(id("work"), 7, vec![], variables).unwrap();
    WorkflowDraft::new("Names", EditorSession::new(document))
}

fn column(caption: &str) -> ColumnSpec {
    ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

fn define(
    draft: &mut WorkflowDraft,
    session: &Rc<()>,
    captions: &[&str],
) -> NativeSortSchemaAttachment {
    let columns = captions.iter().map(|caption| column(caption)).collect();
    let request = draft
        .stage_native_sort_define(session, &id("orders"), columns)
        .unwrap();
    draft.apply_native_sort_define(session, request).unwrap().0
}

/// Sort `orders` by all its columns, as the last step.
fn sort(
    draft: &mut WorkflowDraft,
    session: &Rc<()>,
    columns: &mut NativeSortSchemaAttachment,
    node: &str,
    destination: &str,
) {
    let (source, destination) = (id("orders"), id(destination));
    let document = draft.editor().document();
    let visit = columns.begin_sort_visit(document, session).unwrap();
    let lease = columns
        .sort_lease(document, session, &visit, &source)
        .unwrap();
    let literal = {
        let proof = columns
            .authenticated_schema(document, session, &visit, &source, &lease)
            .unwrap();
        let keys: Vec<_> = proof
            .text_column_choices()
            .unwrap()
            .iter()
            .map(|choice| SortKey {
                column: choice.reference().clone(),
                direction: SortDirection::Asc,
            })
            .collect();
        build_sort_literal(document, &source, &proof, &keys).unwrap()
    };
    let slot = InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: document.body().last().map(|node| node.id().clone()),
        right: None,
    };
    let request = SortInsertion {
        slot,
        node_id: id(node),
        fields: sort_authoring_fields().unwrap(),
        literal: &literal,
        source: &source,
        destination: &destination,
    };
    columns
        .apply_sort(draft, request, session, &visit, &lease)
        .unwrap();
}

/// The names each step of the reopened bytes was saved with.
fn names(bytes: &[u8]) -> Vec<Vec<Option<String>>> {
    let OpenedWorkflow::Editable(draft) = saved::decode_for_run(bytes).unwrap() else {
        panic!("a saved table step reopens");
    };
    assert_eq!(
        draft.to_bytes().unwrap(),
        bytes,
        "reopening changes nothing"
    );
    let steps = draft.editor().document().body().iter();
    steps
        .map(|node| {
            let Node::Action {
                action: Action::Catalog(action),
                ..
            } = node
            else {
                panic!("a Sort step");
            };
            let keys = saved_sort_keys(action).unwrap();
            keys.iter()
                .map(|key| key.column.saved_name().map(str::to_owned))
                .collect()
        })
        .collect()
}

#[test]
fn a_reopened_step_still_knows_the_names_it_was_saved_with() {
    let (mut draft, session) = (draft(), Rc::new(()));
    let mut columns = define(&mut draft, &session, &["Khu vực", "a:b"]);
    sort(&mut draft, &session, &mut columns, "one", "first");
    let bytes = draft.to_bytes().unwrap();
    let before = [Some("Khu vực".to_owned()), Some("a:b".to_owned())];
    assert_eq!(names(&bytes), [before.to_vec()]);

    // A rename keeps the identity of the column. The first step was made with
    // the old name and says so; only a new step has the new name.
    let schema = columns
        .describe_schema(draft.editor().document(), &session, &id("orders"))
        .unwrap();
    let revision = schema.revision().clone();
    let kept: Vec<_> = schema.columns().iter().map(|c| c.id().clone()).collect();
    let change = SchemaChange::Replace {
        expected: revision,
        columns: kept
            .iter()
            .zip(["Region", "a:b"])
            .map(|(id, name)| ColumnChange::Keep {
                id: id.clone(),
                spec: column(name),
            })
            .collect(),
    };
    columns
        .change_described_schema(draft.editor().document(), &session, &id("orders"), change)
        .unwrap();
    sort(&mut draft, &session, &mut columns, "two", "second");
    let after = [Some("Region".to_owned()), Some("a:b".to_owned())];
    assert_eq!(
        names(&draft.to_bytes().unwrap()),
        [before.to_vec(), after.to_vec()]
    );
}

#[test]
fn a_name_too_long_for_the_token_is_left_out_whole() {
    let (mut draft, session) = (draft(), Rc::new(()));
    let fits = "é".repeat(MAX_SAVED_NAME_BYTES / 2);
    let long = format!("{fits}x");
    let mut columns = define(&mut draft, &session, &[&fits, &long]);
    sort(&mut draft, &session, &mut columns, "one", "first");
    assert_eq!(names(&draft.to_bytes().unwrap()), [vec![Some(fits), None]]);
}

#[test]
fn eight_keys_with_long_names_still_fit_one_step() {
    let (mut draft, session) = (draft(), Rc::new(()));
    let captions: Vec<_> = (0..8).map(|n| format!("Column number {n}")).collect();
    let captions: Vec<_> = captions.iter().map(String::as_str).collect();
    let mut columns = define(&mut draft, &session, &captions);
    sort(&mut draft, &session, &mut columns, "one", "first");
    assert_eq!(names(&draft.to_bytes().unwrap())[0].len(), 8);
}
