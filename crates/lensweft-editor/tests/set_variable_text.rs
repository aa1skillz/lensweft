//! The private Set variable authoring slice uses only the existing Text wire tag.

use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditError, Id, Input,
};
use serde_json::{json, Value};

mod own_result;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn candidate(input: Input, output: &str) -> Result<Action, EditError> {
    Action::catalog(
        "var.set",
        1,
        Bindings {
            inputs: [("value".into(), input)].into(),
            outputs: [("value".into(), id(output))].into(),
        },
    )
}

fn seed() -> Value {
    json!({
        "schema_version":1, "workflow_id":"set_text", "name":"Synthetic",
        "revision":7, "resources":[], "subflows":[], "body":[],
        "layout":{"positions":{},"groups":[{"id":"pad","name":"n","members":[]}]},
        "variables":[
            {"id":"text_local","name":"Same","type":"Text","scope":"local"},
            {"id":"text_output","name":"Same","type":"Text","scope":"output"},
            {"id":"text_input","name":"Same","type":"Text","scope":"input"},
            {"id":"flag","name":"Same","type":"Boolean","scope":"local"},
            {"id":"json_dest","name":"Same","type":"JSON","scope":"output"}
        ]
    })
}

fn editable(value: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(value).unwrap()).unwrap()
    else {
        panic!("editable Set variable fixture");
    };
    draft
}

fn insert(action: Action) -> Command {
    use lensweft_editor::InsertionSlot;
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("set_text"),
            revision: 7,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("step"),
        action,
    }
}

#[test]
fn text_set_variable_roundtrips_its_directed_literal_and_writable_ids_then_undoes() {
    let mut draft = editable(&seed());
    let original = draft.to_bytes().unwrap();
    let text = "  007\r\nĐơn  ";
    draft
        .dispatch(insert(
            candidate(Input::Text(text.into()), "text_local").unwrap(),
        ))
        .unwrap();
    let wire = draft.to_bytes().unwrap();
    let exact: Value = serde_json::from_slice(&wire).unwrap();
    assert_eq!(
        exact["body"][0]["inputs"]["value"],
        json!({"kind":"literal","value":{"type":"Text","value":text}})
    );
    assert_eq!(exact["body"][0]["outputs"]["value"], "text_local");
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("v1 Text binding must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().undo_depth(), 1);

    draft
        .dispatch(Command::SetBinding {
            workflow: id("set_text"),
            revision: 8,
            node_id: id("step"),
            binding: Binding::Field {
                action: "var.set".into(),
                version: 1,
                change: Change::Output {
                    key: "value".into(),
                    value: Some(id("text_output")),
                },
            },
        })
        .unwrap();
    let new: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(new["body"][0]["inputs"], exact["body"][0]["inputs"]);
    assert_eq!(new["body"][0]["outputs"]["value"], "text_output");
    draft.dispatch(Command::Undo).unwrap();
    let restored: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(restored["body"], exact["body"]);
    draft.dispatch(Command::Undo).unwrap();
    let mut undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let before: Value = serde_json::from_slice(&original).unwrap();
    undone["revision"] = before["revision"].clone();
    assert_eq!(undone, before);
    assert_eq!(draft.editor().undo_depth(), 0);

    for explicit in ["", " \t "] {
        let mut draft = editable(&seed());
        draft
            .dispatch(insert(
                candidate(Input::Text(explicit.into()), "text_output").unwrap(),
            ))
            .unwrap();
        let exact: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(
            exact["body"][0]["inputs"]["value"]["value"]["value"],
            explicit
        );
    }
}

#[test]
fn text_set_variable_refuses_other_literals_references_and_ineligible_outputs() {
    assert!(candidate(Input::Boolean(false), "text_local").is_err());
    assert!(candidate(Input::Variable(id("text_input")), "text_local").is_err());
    let mut incomplete = Bindings::default();
    incomplete.outputs.insert("value".into(), id("text_local"));
    assert!(Action::catalog("var.set", 1, incomplete).is_err());

    for (destination, error) in [
        ("text_input", EditError::InvalidScope),
        ("flag", EditError::InvalidBinding),
        ("json_dest", EditError::InvalidBinding),
        ("not_declared", EditError::InvalidScope),
    ] {
        let mut draft = editable(&seed());
        let before = draft.to_bytes().unwrap();
        let action = candidate(Input::Text("0007".into()), destination).unwrap();
        assert_eq!(draft.dispatch(insert(action)), Err(error));
        assert!(draft.to_bytes().unwrap() == before);
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    let draft = editable(&seed());
    let action = candidate(Input::Text("0007".into()), "text_local").unwrap();
    let Command::InsertAction { slot, node_id, .. } = insert(action) else {
        unreachable!()
    };
    let mut new_local = draft.editor().document().variables()[0].clone();
    new_local.id = id("fresh");
    new_local.name = "Fresh".into();
    let fresh_action = candidate(Input::Text("0007".into()), "fresh").unwrap();
    let before = draft.to_bytes().unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot,
            node_id,
            action: fresh_action,
            variables: vec![new_local],
        },
    );
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn unsaveable_text_set_variable_does_not_publish_revision_or_undo() {
    let seed = editable(&seed());
    let mut wire: Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
    let compact = serde_json::to_vec(&wire).unwrap().len();
    wire["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact + 1));
    let mut draft = editable(&wire);
    let before = draft.to_bytes().unwrap();
    assert_eq!(before.len(), MAX_WORKFLOW_BYTES);
    let action = candidate(Input::Text("0007".into()), "text_output").unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(action)),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert!(matches!(draft.editor().document().body(), []));
}
