//! Persisted CSV Read insertion into an existing DataTable must remain saveable.

use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES},
    Action, Bindings, Command, EditError, EditorSession, Id, Input, InsertionSlot, Scalar, Scope,
    Variable, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn declarations(scope: Scope) -> [Variable; 2] {
    [
        Variable {
            id: id("csv_source"),
            name: "CSV source".into(),
            ty: Scalar::FilePath,
            scope: Scope::Input,
        },
        Variable {
            id: id("csv_destination"),
            name: "Bảng kết quả".into(),
            ty: Scalar::DataTable,
            scope,
        },
    ]
}

fn editor(scope: Scope) -> EditorSession {
    EditorSession::new(
        WorkflowDocument::with_variables(id("csv_existing"), 1, vec![], declarations(scope).into())
            .unwrap(),
    )
}

fn insert() -> Command {
    let action = Action::catalog(
        "csv.read",
        1,
        Bindings {
            inputs: [("path".into(), Input::Variable(id("csv_source")))].into(),
            outputs: [("table".into(), id("csv_destination"))].into(),
        },
    )
    .unwrap();
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("csv_existing"),
            revision: 1,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("read_csv"),
        action,
    }
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the synthetic draft must stay editable");
    };
    draft
}

fn compact(draft: &WorkflowDraft) -> Vec<u8> {
    let value: serde_json::Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    serde_json::to_vec(&value).unwrap()
}

fn at_headroom(scope: Scope, headroom: usize) -> WorkflowDraft {
    // Use inert metadata to fill the existing limit, not a long CSV path,
    // extra binding modes, or a protected resource fixture.
    let seed = WorkflowDraft::new("", editor(scope));
    let mut value: serde_json::Value = serde_json::from_slice(&compact(&seed)).unwrap();
    let padding = MAX_WORKFLOW_BYTES - headroom - serde_json::to_vec(&value).unwrap().len();
    value["name"] = serde_json::Value::String("x".repeat(padding));
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES - headroom);
    reopen(&bytes)
}

#[test]
fn csv_insert_with_existing_destination_refuses_overflow_before_mutation() {
    for scope in [Scope::Local, Scope::Output] {
        let mut draft = at_headroom(scope, 0);
        let before = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        assert_eq!(before.len(), MAX_WORKFLOW_BYTES);
        let result = draft.dispatch(insert());
        if result.is_ok() {
            assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
            eprintln!("ordinary CSV Insert published a step that cannot be saved");
        }
        assert_eq!(result, Err(EditError::InvalidBinding));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().document().revision(), 1);
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().document().variables(), &declarations(scope));
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);

        // The bare Editor has no persisted metadata or capacity policy.
        let mut bare = editor(scope);
        bare.dispatch(insert()).unwrap();
        assert_eq!(bare.document().variables(), &declarations(scope));
        assert_eq!(bare.undo_depth(), 1);
    }

    let mut invalid = at_headroom(Scope::Input, 0);
    let before = invalid.to_bytes().unwrap();
    assert_eq!(invalid.dispatch(insert()), Err(EditError::InvalidScope));
    assert_eq!(invalid.to_bytes().unwrap(), before);
    assert_eq!(invalid.editor().undo_depth(), 0);
}

#[test]
fn csv_insert_with_existing_destination_fits_at_exact_limit_and_undoes() {
    for scope in [Scope::Local, Scope::Output] {
        let mut small = WorkflowDraft::new("", editor(scope));
        let before = compact(&small).len();
        small.dispatch(insert()).unwrap();
        let growth = compact(&small).len() - before;
        assert!(growth > 0);

        let mut draft = at_headroom(scope, growth);
        let original_history = draft.editor().history_state();
        draft.dispatch(insert()).unwrap();
        let saved = draft.to_bytes().unwrap();
        assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
        assert_eq!(draft.editor().document().revision(), 2);
        assert_eq!(draft.editor().document().variables(), &declarations(scope));
        assert_eq!(draft.editor().undo_depth(), 1);

        let wire: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        let step = &wire["body"][0];
        assert_eq!(step["action"], "csv.read");
        assert_eq!(step["inputs"]["path"]["id"], "csv_source");
        assert_eq!(step["outputs"]["table"], "csv_destination");
        assert_eq!(reopen(&saved).to_bytes().unwrap(), saved);

        draft.dispatch(Command::Undo).unwrap();
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().document().variables(), &declarations(scope));
        assert_eq!(draft.editor().history_state(), original_history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.to_bytes().is_ok());
    }
}
