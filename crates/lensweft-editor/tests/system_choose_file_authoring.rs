use lensweft_catalog::{availability, resolve, Availability, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const FILE: &str = "system.choose_file";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn variable(key: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(key),
        name: "Same label".into(),
        scope,
        ty,
    }
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert resource chooser",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("chooser"),
                7,
                vec![],
                vec![
                    variable("file_local", Scope::Local, Scalar::FilePath),
                    variable("file_out", Scope::Output, Scalar::FilePath),
                    variable("file_input", Scope::Input, Scalar::FilePath),
                    variable("text_input", Scope::Input, Scalar::Text),
                    variable("text_local", Scope::Local, Scalar::Text),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("chooser"),
        revision: 7,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn bindings(key: &str, selected: &str, filter: Option<Input>) -> Bindings {
    Bindings {
        inputs: filter
            .map(|input| ("filter".into(), input))
            .into_iter()
            .collect(),
        outputs: [(key.into(), id(selected))].into(),
    }
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("choose"),
        action,
    }
}

#[test]
fn chooser_roundtrips_existing_outputs_and_preserves_the_distinct_optional_filter_modes() {
    for (name, key, output, filter, expected) in [
        (FILE, "file", "file_local", None, json!({})),
        (
            FILE,
            "file",
            "file_out",
            Some(Input::Text(String::new())),
            json!({"filter":{"kind":"literal","value":{"type":"Text","value":""}}}),
        ),
        (
            FILE,
            "file",
            "file_out",
            Some(Input::Text("  A \t Đ\u{301}\n *  ".into())),
            json!({"filter":{"kind":"literal","value":{"type":"Text","value":"  A \t Đ\u{301}\n *  "}}}),
        ),
        (
            FILE,
            "file",
            "file_local",
            Some(Input::Variable(id("text_input"))),
            json!({"filter":{"kind":"variable","id":"text_input"}}),
        ),
    ] {
        let node = Action::catalog(name, 1, bindings(key, output, filter)).unwrap();
        let mut draft = draft();
        let before = draft.editor().document().variables().to_vec();
        draft.dispatch_with_diagnostic(insert(node)).unwrap();
        let bytes = draft.to_bytes().unwrap();
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            wire["body"][0],
            json!({
                "kind":"action","action":name,"version":1,"id":"choose",
                "inputs":expected,"outputs":{(key):output},
            })
        );
        assert_eq!(wire["resources"], json!([]));
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("exact inert chooser must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(reopened.editor().document().variables(), before);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(availability(name, Some(1)), Availability::Unsupported);
        assert!(draft
            .dispatch(Command::SetBinding {
                workflow: id("chooser"),
                revision: 8,
                node_id: id("choose"),
                binding: Binding::Field {
                    action: name.into(),
                    version: 1,
                    change: Change::Output {
                        key: key.into(),
                        value: Some(id(output))
                    },
                },
            })
            .is_err());
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn chooser_has_only_the_exact_signed_directed_rows() {
    let entry = resolve(FILE, Some(1)).unwrap();
    let Kind::Action(descriptor) = &entry.kind else {
        panic!("exact signed action");
    };
    assert_eq!(descriptor.effect, Effect::Conditional);
    assert_eq!(descriptor.capabilities, ["user.prompt"]);
    let [input, output] = descriptor.fields else {
        panic!("only the exact approved File rows");
    };
    assert_eq!(
        (input.key, &input.role, &input.ty, input.required),
        ("filter", &Role::Input, &FieldType::Text, false)
    );
    assert_eq!(
        (output.key, &output.role, &output.ty, output.required),
        ("file", &Role::Output, &FieldType::FilePath, true)
    );
    assert!(Action::catalog(FILE, 2, bindings("file", "file_out", None)).is_err());
    let folder_with_wrong_type = Action::catalog(
        "system.choose_folder",
        1,
        bindings("folder", "file_out", None),
    )
    .unwrap();
    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    assert!(draft.dispatch(insert(folder_with_wrong_type)).is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert!(Action::catalog(FILE, 1, bindings("folder", "folder_out", None)).is_err());
    assert!(Action::catalog(
        FILE,
        1,
        bindings("file", "file_out", Some(Input::Boolean(false)))
    )
    .is_err());
}

#[test]
fn chooser_rejects_retired_read_only_wrong_scope_and_prospective_local_destinations_atomically() {
    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    for (name, key, output, filter) in [
        (FILE, "file", "file_input", None),
        (FILE, "file", "text_local", None),
        (FILE, "file", "retired", None),
        (
            FILE,
            "file",
            "file_out",
            Some(Input::Variable(id("file_input"))),
        ),
        (
            FILE,
            "file",
            "file_out",
            Some(Input::Variable(id("text_local"))),
        ),
    ] {
        let node = Action::catalog(name, 1, bindings(key, output, filter)).unwrap();
        assert!(draft.dispatch(insert(node)).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    let node = Action::catalog(FILE, 1, bindings("file", "new", None)).unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("choose"),
            action: node,
            variables: vec![Variable {
                name: "New result".into(),
                ..variable("new", Scope::Local, Scalar::FilePath)
            }],
        },
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn chooser_edit_at_workflow_wire_limit_refuses_without_changing_the_draft() {
    let mut wire: Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    let name = wire["name"].as_str().unwrap().len();
    wire["name"] = json!("n".repeat(padding + name));
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
        panic!("exact cap fixture");
    };
    let node = Action::catalog(FILE, 1, bindings("file", "file_out", None)).unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(node)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().undo_depth(), 0);
}
