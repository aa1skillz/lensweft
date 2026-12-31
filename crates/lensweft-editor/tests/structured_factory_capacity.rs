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
        Command::InsertActionWithLocals {
            slot: InsertionSlot {
                workflow: id("structured"),
                revision: 0,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("parse"),
            action,
            variables: vec![Variable {
                id: id("local"),
                name: "Parsed".into(),
                scope: Scope::Local,
                ty: Scalar::Json,
            }],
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

#[test]
fn local_list_declaration_checks_exact_compact_capacity_without_publishing_orphan() {
    use lensweft_editor::{workflow::WorkflowError, EditError};

    fn add(key: &str, revision: u64, scope: Scope) -> Command {
        Command::AddVariable {
            workflow: id("structured"),
            revision,
            variable: Variable {
                id: id(key),
                name: if key == "parts" {
                    "Parts"
                } else {
                    "Extra parts"
                }
                .into(),
                scope,
                ty: Scalar::List,
            },
        }
    }

    // Measure the real admitted shape at a small size. Only the opaque
    // workflow name is then padded, so the first add lands at the compact cap.
    let mut sample = draft();
    sample
        .dispatch_with_diagnostic(add("parts", 0, Scope::Local))
        .unwrap();
    let compact: serde_json::Value = serde_json::from_slice(&sample.to_bytes().unwrap()).unwrap();
    let available = MAX_WORKFLOW_BYTES - serde_json::to_vec(&compact).unwrap().len();
    let seed = draft();
    let original = seed.editor().document().clone();
    let name = "n".repeat(available + 1);
    let mut live = WorkflowDraft::new(&name, EditorSession::new(original.clone()));
    assert!(live.to_bytes().is_ok());

    live.dispatch_with_diagnostic(add("parts", 0, Scope::Local))
        .unwrap();
    let wire = live.to_bytes().unwrap();
    assert_eq!(wire.len(), MAX_WORKFLOW_BYTES);
    let history = live.editor().history_state();
    let admitted = live.editor().document().clone();
    assert_eq!(admitted.revision(), 1);
    assert_eq!(admitted.body(), original.body());
    assert_eq!(
        &admitted.variables()[..original.variables().len()],
        original.variables()
    );
    let declaration = admitted.variables().last().unwrap();
    assert_eq!(declaration.id, id("parts"));
    assert_eq!(
        (declaration.scope, declaration.ty),
        (Scope::Local, Scalar::List)
    );
    assert_eq!(live.editor().undo_depth(), 1);

    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("the exact-limit List declaration must reopen as editable");
    };
    assert_eq!(reopened.editor().document(), &admitted);
    assert!(reopened.to_bytes().unwrap() == wire);
    assert_eq!(reopened.editor().undo_depth(), 0);

    // The bare model accepts a second exact typed declaration, but the
    // persisted codec cannot save that prospective state at this boundary.
    let mut unbounded = EditorSession::new(admitted.clone());
    unbounded
        .dispatch(add("extra_parts", 1, Scope::Local))
        .unwrap();
    assert!(matches!(
        WorkflowDraft::new(&name, unbounded).to_bytes(),
        Err(WorkflowError::TooLarge)
    ));

    assert_eq!(
        live.dispatch_with_diagnostic(add("extra_parts", 0, Scope::Local)),
        Err(DraftEditError::Edit(EditError::StaleRevision {
            expected: 0,
            actual: 1
        }))
    );
    assert_eq!(
        live.dispatch_with_diagnostic(add("extra_parts", 1, Scope::Input)),
        Err(DraftEditError::Edit(EditError::InvalidScope))
    );
    assert_eq!(
        live.dispatch_with_diagnostic(Command::DeclareWorkflowInput {
            workflow: id("structured"),
            revision: 1,
            variable: Variable {
                id: id("list_input"),
                name: "Parts input".into(),
                scope: Scope::Input,
                ty: Scalar::List,
            },
        }),
        Err(DraftEditError::Edit(EditError::InvalidBinding))
    );
    assert_eq!(
        live.dispatch_with_diagnostic(add("extra_parts", 1, Scope::Local)),
        Err(DraftEditError::WireTooLarge),
        "the second Local List must be refused before creating an unsavable draft"
    );
    assert_eq!(live.editor().document(), &admitted);
    assert_eq!(live.editor().history_state(), history);
    assert_eq!(live.editor().undo_depth(), 1);
    assert!(live.to_bytes().unwrap() == wire);

    live.dispatch(Command::Undo).unwrap();
    assert_eq!(live.editor().document().revision(), 2);
    assert_eq!(live.editor().document().body(), original.body());
    assert_eq!(live.editor().document().variables(), original.variables());
    assert_eq!(live.editor().undo_depth(), 0);
    assert!(live.to_bytes().is_ok());
}
