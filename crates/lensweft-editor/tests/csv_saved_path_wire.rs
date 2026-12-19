//! Exact saved CSV FilePath authoring only; paths are inert strings.
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Binding, Change, Command, EditError, EditorSession, Id, Input,
};
use serde_json::{json, Value};

const OTHER: &str = "path_declaration_with_a_longer_id";

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn fixture(full: bool) -> WorkflowDraft {
    let mut wire = json!({
        "schema_version":1,"workflow_id":"saved_csv_path","name":"Saved CSV Path",
        "revision":7,"resources":[],"subflows":[],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
        "variables":[
            {"id":OTHER,"name":"CSV source","type":"FilePath","scope":"input"},
            {"id":"not_an_input","name":"Other path","type":"FilePath","scope":"local"},
            {"id":"output","name":"Rows","type":"DataTable","scope":"local"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"a"}},
                      "delimiter":{"kind":"literal","value":{"type":"Text","value":"\t"}}},
            "outputs":{"table":"output"}
        }]
    });
    if full {
        let pad = 1 + MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(pad));
    }
    let bytes = serde_json::to_vec(&wire).unwrap();
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!("inert authorized CSV declaration must decode");
    };
    if full {
        assert_eq!(draft.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
        assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    }
    draft
}

fn set_path(value: Input) -> Command {
    Command::SetBinding {
        workflow: id("saved_csv_path"),
        revision: 7,
        node_id: id("read"),
        binding: Binding::Field {
            action: "csv.read".into(),
            version: 1,
            change: Change::Input {
                key: "path".into(),
                value: Some(value),
            },
        },
    }
}

#[test]
fn saved_csv_path_capacity_refuses_literal_and_workflow_input_atomically() {
    for value in [
        Input::FilePath("path-never-opened.csv".into()),
        Input::Variable(id(OTHER)),
    ] {
        let mut draft = fixture(true);
        let before = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let change = set_path(value);
        let mut bare = EditorSession::new(draft.editor().document().clone());
        bare.dispatch(change.clone())
            .expect("valid typed authoring of the existing path");
        assert_eq!(bare.undo_depth(), 1);
        let result = draft.dispatch_with_diagnostic(change);
        if result.is_ok() {
            assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
            eprintln!("stock publishes a valid typed path that the v1 encoder cannot save");
        }
        assert_eq!(result, Err(DraftEditError::WireTooLarge));
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
}

#[test]
fn saved_csv_path_bounded_rebind_keeps_tab_omission_and_destination() {
    use EditError::{InvalidBinding, InvalidScope};
    let mut draft = fixture(false);
    let before = draft.to_bytes().unwrap();
    for (invalid, error) in [
        (Input::Text("not-a-FilePath".into()), InvalidBinding),
        (Input::Variable(id("not_an_input")), InvalidScope),
    ] {
        assert_eq!(
            draft.dispatch_with_diagnostic(set_path(invalid)),
            Err(DraftEditError::Edit(error))
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
    draft
        .dispatch(set_path(Input::FilePath("a".into())))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    draft
        .dispatch(set_path(Input::Variable(id(OTHER))))
        .unwrap();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":OTHER});
    let after = draft.to_bytes().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&after).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&after).unwrap() else {
        panic!("the actual saved path must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), after);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    let mut restored: Value = serde_json::from_slice(&before).unwrap();
    restored["revision"] = json!(9);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        restored
    );
    assert_eq!(draft.editor().undo_depth(), 0);
}
