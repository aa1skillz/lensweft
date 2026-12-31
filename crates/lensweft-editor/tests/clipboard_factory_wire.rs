use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "n",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("clip_wire_probe"),
                3,
                vec![],
                vec![Variable {
                    id: id("dest"),
                    name: "Existing Text destination".into(),
                    ty: Scalar::Text,
                    scope: Scope::Output,
                }],
            )
            .unwrap(),
        ),
    )
}

fn insert() -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("clip_wire_probe"),
            revision: 3,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("read_clipboard"),
        action: Action::catalog(
            "clipboard.read",
            1,
            Bindings {
                outputs: [("text".into(), id("dest"))].into(),
                ..Default::default()
            },
        )
        .unwrap(),
    }
}

#[test]
fn clipboard_read_authoring_at_wire_cap_is_refused_before_publication() {
    let mut wire: serde_json::Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
    let fixture = serde_json::to_vec(&wire).unwrap();
    assert_eq!(fixture.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&fixture).unwrap() else {
        panic!("bounded fixture must open");
    };
    assert_eq!(draft.to_bytes().unwrap(), fixture);
    let history = draft.editor().history_state();
    let result = draft.dispatch_with_diagnostic(insert());
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("unguarded Clipboard Read authoring published an unsaveable draft");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.editor().document().revision(), 3);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), fixture);
}

#[test]
fn clipboard_read_existing_wire_reopens_and_undoes_without_touching_resources() {
    let mut draft = draft();
    draft.dispatch_with_diagnostic(insert()).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("existing Clipboard Read wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(wire["resources"], serde_json::json!([]));
    assert_eq!(wire["body"][0]["inputs"], serde_json::json!({}));
    assert_eq!(wire["body"][0]["outputs"]["text"], "dest");
    draft.dispatch(Command::Undo).unwrap();
    assert!(draft.editor().document().body().is_empty());
    assert_eq!(draft.editor().undo_depth(), 0);
}

fn first_local_draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "n",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("clip_wire_probe"),
                3,
                vec![],
                vec![
                    Variable {
                        id: id("only_input"),
                        name: "Read only".into(),
                        ty: Scalar::Text,
                        scope: Scope::Input,
                    },
                    Variable {
                        id: id("wrong_type"),
                        name: "Not Text".into(),
                        ty: Scalar::Boolean,
                        scope: Scope::Output,
                    },
                ],
            )
            .unwrap(),
        ),
    )
}

fn insert_first_local(sc: Scope, ty: Scalar, name: &str) -> Command {
    let Command::InsertAction {
        slot,
        node_id,
        action,
    } = insert()
    else {
        unreachable!()
    };
    Command::InsertActionWithLocals {
        slot,
        node_id,
        action,
        variables: vec![Variable {
            id: id("dest"),
            name: name.into(),
            ty,
            scope: sc,
        }],
    }
}

#[test]
fn clipboard_read_first_local_at_wire_cap_refuses_both_changes() {
    let seed = first_local_draft().to_bytes().unwrap();
    let mut wire: serde_json::Value = serde_json::from_slice(&seed).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
    let fixture = serde_json::to_vec(&wire).unwrap();
    assert_eq!(fixture.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&fixture).unwrap() else {
        panic!("bounded fixture must open");
    };
    assert_eq!(draft.to_bytes().unwrap(), fixture);
    let history = draft.editor().history_state();
    let result = draft.dispatch_with_diagnostic(insert_first_local(
        Scope::Local,
        Scalar::Text,
        "Destination",
    ));
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("unguarded Clipboard Read with named Local published an unsaveable draft");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), fixture);
}

#[test]
fn clipboard_read_first_local_roundtrips_undoes_and_refuses_an_untypeable_declaration() {
    let mut draft = first_local_draft();
    let before = draft.to_bytes().unwrap();
    for (scope, ty, name) in [
        (
            Scope::Output,
            Scalar::Text,
            "Author cannot create an output here",
        ),
        (Scope::Local, Scalar::Boolean, "Wrong type"),
        (Scope::Local, Scalar::Text, "  "),
        (Scope::Local, Scalar::Text, "Read only"),
    ] {
        assert!(draft
            .dispatch_with_diagnostic(insert_first_local(scope, ty, name))
            .is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    draft
        .dispatch_with_diagnostic(insert_first_local(Scope::Local, Scalar::Text, "Kết quả"))
        .unwrap();
    let bytes = draft.to_bytes().unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("actual saved named Local Text");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(wire["resources"], serde_json::json!([]));
    assert_eq!(wire["body"][0]["inputs"], serde_json::json!({}));
    assert_eq!(wire["body"][0]["outputs"]["text"], "dest");
    assert_eq!(
        wire["variables"][2],
        serde_json::json!({"id":"dest","name":"Kết quả","type":"Text","scope":"local"})
    );
    draft.dispatch(Command::Undo).unwrap();
    assert!(draft.editor().document().body().is_empty());
    assert_eq!(
        draft.editor().document().variables(),
        first_local_draft().editor().document().variables()
    );
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn clipboard_write_existing_literal_is_checked_before_publishing_an_unsaveable_insert() {
    let mut wire: serde_json::Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = "n".repeat(padding + 1).into();
    let fixture = serde_json::to_vec(&wire).unwrap();
    assert_eq!(fixture.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&fixture).unwrap() else {
        panic!("bounded fixture must open");
    };
    let Command::InsertAction { slot, node_id, .. } = insert() else {
        unreachable!();
    };
    let action = Action::catalog(
        "clipboard.write",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("   opaque text   ".into()))].into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(Command::InsertAction {
            slot,
            node_id,
            action
        }),
        Err(DraftEditError::WireTooLarge),
    );
    assert_eq!(draft.to_bytes().unwrap(), fixture);
    assert_eq!(draft.editor().undo_depth(), 0);
}
