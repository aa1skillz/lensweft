use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "n",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("structured"),
                0,
                vec![],
                vec![Variable {
                    id: id("out"),
                    name: "JSON".into(),
                    scope: Scope::Output,
                    ty: Scalar::Json,
                }],
            )
            .unwrap(),
        ),
    )
}

fn parse() -> Action {
    Action::catalog(
        "data.parse_json",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("null".into()))].into(),
            outputs: [("value".into(), id("out"))].into(),
        },
    )
    .unwrap()
}

fn full(seed: WorkflowDraft) -> WorkflowDraft {
    let mut value: serde_json::Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
    let length = serde_json::to_vec(&value).unwrap().len();
    value["name"] = serde_json::Value::String("n".repeat(MAX_WORKFLOW_BYTES - length + 1));
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!("editable seed")
    };
    draft
}

fn refuses(mut draft: WorkflowDraft, command: Command) {
    let bytes = draft.to_bytes().unwrap();
    let document = draft.editor().document().clone();
    let history = draft.editor().history_state();
    let undo = draft.editor().undo_depth();
    assert_eq!(
        draft.dispatch_with_diagnostic(command),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().document(), &document);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), undo);
}

#[test]
fn parse_json_atomic_local_checks_capacity_before_either_half_is_published() {
    let action = Action::catalog(
        "data.parse_json",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("null".into()))].into(),
            outputs: [("value".into(), id("local"))].into(),
        },
    )
    .unwrap();
    refuses(
        full(draft()),
        Command::InsertActionWithLocal {
            slot: InsertionSlot {
                workflow: id("structured"),
                revision: 0,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("parse"),
            action,
            variable: Variable {
                id: id("local"),
                name: "Parsed".into(),
                scope: Scope::Local,
                ty: Scalar::Json,
            },
        },
    );
}

#[test]
fn parse_json_saved_edit_checks_the_full_encoded_wire() {
    let mut seed = draft();
    seed.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("structured"),
            revision: 0,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("parse"),
        action: parse(),
    })
    .unwrap();
    for binding in [
        Binding::Field {
            action: "data.parse_json".into(),
            version: 1,
            change: Change::Input {
                key: "text".into(),
                value: Some(Input::Text("larger than null".into())),
            },
        },
        catalog_binding(
            Action::catalog(
                "data.parse_json",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Text("larger than null".into()))].into(),
                    outputs: [("value".into(), id("out"))].into(),
                },
            )
            .unwrap(),
        ),
    ] {
        let OpenedWorkflow::Editable(copy) = decode(&seed.to_bytes().unwrap()).unwrap() else {
            panic!("editable")
        };
        refuses(
            full(copy),
            Command::SetBinding {
                workflow: id("structured"),
                revision: 1,
                node_id: id("parse"),
                binding,
            },
        );
    }
}

#[test]
fn local_json_declaration_preserves_wire_and_history_on_overflow() {
    refuses(
        full(draft()),
        Command::AddVariable {
            workflow: id("structured"),
            revision: 0,
            variable: Variable {
                id: id("local"),
                name: "Parsed".into(),
                scope: Scope::Local,
                ty: Scalar::Json,
            },
        },
    );
}

fn catalog_binding(action: Action) -> Binding {
    let Action::Catalog(catalog) = action else {
        panic!("catalog")
    };
    Binding::Catalog(catalog)
}
