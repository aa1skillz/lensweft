//! Review of column names in saved table steps: the shared size budget.
use lensweft_editor::workflow::{
    column_identity::{authoring_provider::ColumnSpec, saved, SortDirection, SortKey},
    sort_binding::{build_sort_literal, sort_authoring_fields, SortInsertion},
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{
    EditorSession, Id, InsertionSlot, Scalar, Scope, Variable, WorkflowDocument,
};
use std::rc::Rc;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

/// Sort by all of eight columns, save, and open the bytes again.
fn sort_by_eight(name: impl Fn(usize) -> String) -> Result<(), String> {
    let variables = [("orders", Scope::Input), ("sorted", Scope::Output)]
        .map(|(name, scope)| Variable {
            id: id(name),
            name: name.into(),
            ty: Scalar::DataTable,
            scope,
        })
        .into();
    let document = WorkflowDocument::with_variables(id("work"), 7, vec![], variables).unwrap();
    let mut draft = WorkflowDraft::new("Names", EditorSession::new(document));
    let (session, orders, sorted) = (Rc::new(()), id("orders"), id("sorted"));
    let specs = (0..8)
        .map(|index| ColumnSpec {
            caption: name(index),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        })
        .collect();
    let request = draft
        .stage_native_sort_define(&session, &orders, specs)
        .unwrap();
    let (mut columns, _) = draft.apply_native_sort_define(&session, request).unwrap();
    let document = draft.editor().document();
    let visit = columns.begin_sort_visit(document, &session).unwrap();
    let lease = columns
        .sort_lease(document, &session, &visit, &orders)
        .unwrap();
    let literal = {
        let proof = columns
            .authenticated_schema(document, &session, &visit, &orders, &lease)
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
        build_sort_literal(document, &orders, &proof, &keys).map_err(|e| format!("{e:?}"))?
    };
    let request = SortInsertion {
        slot: InsertionSlot {
            workflow: document.id().clone(),
            revision: document.revision(),
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("step"),
        fields: sort_authoring_fields().unwrap(),
        literal: &literal,
        source: &orders,
        destination: &sorted,
    };
    columns
        .apply_sort(&mut draft, request, &session, &visit, &lease)
        .map_err(|e| format!("{e:?}"))?;
    let bytes = draft.to_bytes().unwrap();
    match saved::decode_for_run(&bytes).unwrap() {
        OpenedWorkflow::Editable(again) => assert_eq!(again.to_bytes().unwrap(), bytes),
        _ => return Err("not editable after reopening".into()),
    }
    Ok(())
}

#[test]
fn eight_short_names_fit_one_sort() {
    assert_eq!(sort_by_eight(|index| format!("Column {index}")), Ok(()));
}

/// The same eight columns could be sorted before names were stored. Names that
/// do not fit are meant to be left out, not to refuse the step.
#[test]
fn eight_names_of_eighty_bytes_can_still_be_sorted() {
    assert_eq!(
        sort_by_eight(|index| format!("{index}{}", "x".repeat(79))),
        Ok(())
    );
}

/// JSON writes each quote as two bytes.
#[test]
fn eight_names_with_many_quotes_can_still_be_sorted() {
    assert_eq!(
        sort_by_eight(|index| format!("{index}{}", "\"".repeat(40))),
        Ok(())
    );
}
