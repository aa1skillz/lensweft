use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};

mod own_result;
fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}
fn variable(key: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(key),
        name: key.into(),
        scope,
        ty,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "n",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("session_test"),
                1,
                vec![],
                vec![
                    variable("out", Scope::Output, Scalar::Record),
                    variable("local", Scope::Local, Scalar::Record),
                    variable("input", Scope::Input, Scalar::Record),
                    variable("text", Scope::Output, Scalar::Text),
                ],
            )
            .unwrap(),
        ),
    )
}
fn bindings(key: &str) -> Bindings {
    Bindings {
        outputs: [("state".into(), id(key))].into(),
        ..Default::default()
    }
}
fn action(key: &str) -> Action {
    Action::catalog("system.session", 1, bindings(key)).unwrap()
}
fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("session_test"),
        revision: 1,
        scope: vec![],
        left: None,
        right: None,
    }
}
fn insert(key: &str) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("session"),
        action: action(key),
    }
}

#[test]
fn declared_record_round_trips_and_undoes_without_effects() {
    for key in ["out", "local"] {
        let mut draft = draft();
        draft.dispatch_with_diagnostic(insert(key)).unwrap();
        let bytes = draft.to_bytes().unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wire["resources"], serde_json::json!([]));
        assert_eq!(
            wire["body"][0],
            serde_json::json!({
                "kind":"action","id":"session","action":"system.session","version":1,
                "inputs":{},"outputs":{"state":key}
            })
        );
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("exact inert authoring must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(draft
            .dispatch(Command::SetBinding {
                workflow: id("session_test"),
                revision: 2,
                node_id: id("session"),
                binding: Binding::Field {
                    action: "system.session".into(),
                    version: 1,
                    change: Change::Output {
                        key: "state".into(),
                        value: Some(id("local"))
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
fn wrong_identity_scope_and_wire_are_refused_atomically() {
    assert!(Action::catalog("system.session", 1, Bindings::default()).is_err());
    assert!(Action::catalog("system.session", 2, bindings("out")).is_err());
    let mut unknown = bindings("out");
    unknown.outputs.insert("other".into(), id("out"));
    assert!(Action::catalog("system.session", 1, unknown).is_err());
    let mut unexpected = bindings("out");
    unexpected
        .inputs
        .insert("state".into(), Input::Text("anything".into()));
    assert!(Action::catalog("system.session", 1, unexpected).is_err());

    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    for key in ["input", "text", "missing"] {
        assert!(draft.dispatch(insert(key)).is_err());
    }
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("session"),
            action: action("new"),
            variables: vec![variable("new", Scope::Local, Scalar::Record)],
        },
    );
    let mut stale = slot();
    stale.revision += 1;
    assert!(draft
        .dispatch(Command::InsertAction {
            slot: stale,
            node_id: id("session"),
            action: action("out"),
        })
        .is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn unpersistable_insert_is_refused_before_mutation() {
    let mut wire: serde_json::Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
    let baseline_compact = serde_json::to_vec(&wire).unwrap().len();
    let mut ordinary = draft();
    ordinary.dispatch_with_diagnostic(insert("out")).unwrap();
    let mut inserted_wire: serde_json::Value =
        serde_json::from_slice(&ordinary.to_bytes().unwrap()).unwrap();
    let inserted_compact = serde_json::to_vec(&inserted_wire).unwrap().len();
    assert!(inserted_compact > baseline_compact);

    // First allow the very same insertion when its compact encoding fits exactly.
    wire["name"] = "n".repeat(MAX_WORKFLOW_BYTES - inserted_compact + 1).into();
    let fitting_bytes = serde_json::to_vec(&wire).unwrap();
    assert!(fitting_bytes.len() < MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut fitting) = decode(&fitting_bytes).unwrap() else {
        panic!("fitting fixture");
    };
    fitting.dispatch_with_diagnostic(insert("out")).unwrap();
    assert_eq!(fitting.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    assert_eq!(fitting.editor().undo_depth(), 1);

    // The encoder can fall back from pretty to compact: fill the compact budget.
    wire["name"] = "n".repeat(MAX_WORKFLOW_BYTES - baseline_compact + 1).into();
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    inserted_wire["name"] = wire["name"].clone();
    assert!(serde_json::to_vec(&inserted_wire).unwrap().len() > MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
        panic!("exact-cap fixture");
    };
    let admitted = draft.to_bytes().unwrap();
    assert_eq!(admitted.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(
        draft.dispatch_with_diagnostic(insert("out")),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(draft.to_bytes().unwrap() == admitted);
    assert_eq!(draft.editor().undo_depth(), 0);
}
