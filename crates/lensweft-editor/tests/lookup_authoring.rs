use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Node, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}

fn bindings(table: &str, key: &str, dest: &str) -> Bindings {
    Bindings {
        inputs: [
            ("table".into(), Input::Variable(id(table))),
            ("key".into(), Input::Variable(id(key))),
        ]
        .into(),
        outputs: [("record".into(), id(dest))].into(),
    }
}

fn draft() -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Opaque lookup",
        EditorSession::new(WorkflowDocument::new(id("flow"), 0, vec![]).unwrap()),
    );
    for (revision, (name, ty)) in [
        ("table", Scalar::DataTable),
        ("key", Scalar::Record),
        ("alternate", Scalar::Record),
        ("text", Scalar::Text),
        ("path", Scalar::FilePath),
    ]
    .into_iter()
    .enumerate()
    {
        draft
            .dispatch(Command::DeclareWorkflowInput {
                workflow: id("flow"),
                revision: revision as u64,
                variable: variable(name, ty, Scope::Input),
            })
            .unwrap();
    }
    draft
}

fn command(revision: u64, selected: Bindings) -> Command {
    Command::InsertActionWithLocals {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("lookup"),
        action: Action::catalog("data.lookup", 1, selected).unwrap(),
        variables: vec![variable("result", Scalar::Record, Scope::Local)],
    }
}

fn edit(revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("lookup"),
        binding: Binding::Field {
            action: "data.lookup".into(),
            version: 1,
            change,
        },
    }
}

fn key(reference: &str) -> Change {
    Change::Input {
        key: "key".into(),
        value: Some(Input::Variable(id(reference))),
    }
}

fn lookup_key(draft: &WorkflowDraft) -> Id {
    let [Node::Action {
        action: Action::Catalog(node),
        ..
    }] = draft.editor().document().body()
    else {
        panic!("expected one typed lookup");
    };
    let Input::Variable(id) = &node.bindings().inputs["key"] else {
        panic!("reference only");
    };
    id.clone()
}

#[test]
fn approved_reference_only_shape_reopens_editable() {
    let wire = json!({
      "schema_version": 1, "workflow_id": "flow", "name": "Ready", "revision": 3,
      "variables": [
        {"id":"table","name":"Source table","type":"DataTable","scope":"input"},
        {"id":"key","name":"Search key","type":"Record","scope":"input"},
        {"id":"record","name":"Selected record","type":"Record","scope":"output"}
      ],
      "resources": [], "subflows": [], "layout": {"positions": {}},
      "body": [{
        "kind":"action","id":"step","action":"data.lookup","version":1,
        "inputs":{"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"key"}},
        "outputs":{"record":"record"}
      }]
    });
    assert!(matches!(
        decode(&serde_json::to_vec(&wire).unwrap()).unwrap(),
        OpenedWorkflow::Editable(_)
    ));
    assert_eq!(
        availability("data.lookup", Some(1)),
        Availability::Unsupported
    );
}

#[test]
fn rebind_save_as_reopen_and_undo_preserve_exact_references() {
    let mut draft = draft();
    draft
        .dispatch(command(5, bindings("table", "key", "result")))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 6);
    assert_eq!(lookup_key(&draft), id("key"));
    draft.dispatch(edit(6, key("alternate"))).unwrap();
    assert_eq!(lookup_key(&draft), id("alternate"));
    draft.dispatch(edit(7, key("alternate"))).unwrap();
    assert_eq!(draft.editor().undo_depth(), 7);

    let dir = tempfile::tempdir().unwrap();
    let edited_path = dir.path().join("edited.lwflow");
    draft.save_as(&edited_path).unwrap();
    let edited = std::fs::read(&edited_path).unwrap();
    assert_eq!(edited, draft.to_bytes().unwrap());
    let OpenedWorkflow::Editable(reopened) = open(&edited_path).unwrap() else {
        panic!("expected editable");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
    assert_eq!(lookup_key(&reopened), id("alternate"));
    let wire: Value = serde_json::from_slice(&edited).unwrap();
    assert_eq!(
        wire["body"][0]["inputs"],
        json!({"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"alternate"}})
    );
    assert_eq!(wire["body"][0]["outputs"], json!({"record":"result"}));
    assert_eq!(
        wire["variables"][5],
        json!({"id":"result","name":"result","type":"Record","scope":"local"})
    );

    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(lookup_key(&draft), id("key"));
    let restored_path = dir.path().join("restored.lwflow");
    draft.save_as(&restored_path).unwrap();
    let OpenedWorkflow::Editable(restored) = open(&restored_path).unwrap() else {
        panic!("expected restored editable");
    };
    assert_eq!(lookup_key(&restored), id("key"));
    assert_eq!(restored.editor().document().revision(), 8);
    assert_eq!(std::fs::read(edited_path).unwrap(), edited);
    draft.dispatch(Command::Undo).unwrap();
    assert!(!draft
        .editor()
        .document()
        .variables()
        .iter()
        .any(|v| v.id == id("result")));
    assert!(draft.editor().document().body().is_empty());
}

#[test]
fn invalid_edit_never_changes_lookup_or_undo() {
    let mut draft = draft();
    for (table, key, dest, reason) in [
        ("text", "key", "result", EditError::InvalidBinding),
        ("table", "text", "result", EditError::InvalidBinding),
        ("table", "result", "result", EditError::InvalidScope),
        ("table", "key", "key", EditError::InvalidBinding),
    ] {
        let before = draft.to_bytes().unwrap();
        assert_eq!(
            draft.dispatch(command(5, bindings(table, key, dest))),
            Err(reason)
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 5);
    }
    draft
        .dispatch(command(5, bindings("table", "key", "result")))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    for (revision, change, reason) in [
        (
            5,
            key("alternate"),
            EditError::StaleRevision {
                expected: 5,
                actual: 6,
            },
        ),
        (6, key("result"), EditError::InvalidScope),
        (6, key("text"), EditError::InvalidBinding),
        (6, key("missing"), EditError::InvalidScope),
        (
            6,
            Change::Output {
                key: "record".into(),
                value: Some(id("alternate")),
            },
            EditError::InvalidScope,
        ),
        (
            6,
            Change::Input {
                key: "key".into(),
                value: Some(Input::Text("007".into())),
            },
            EditError::InvalidBinding,
        ),
        (
            6,
            Change::Input {
                key: "table".into(),
                value: Some(Input::FilePath("fixture.csv".into())),
            },
            EditError::InvalidBinding,
        ),
    ] {
        assert_eq!(draft.dispatch(edit(revision, change)), Err(reason));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 6);
    }
}

#[test]
fn unsupported_wire_remains_lossless_and_other_actions_keep_their_subset() {
    let mut draft = draft();
    draft
        .dispatch(command(5, bindings("table", "key", "result")))
        .unwrap();
    let complete: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    for field in [
        Some(
            json!({"kind":"literal","value":{"type":"Record","value":{"id":{"type":"Text","value":"007"}}}}),
        ),
        Some(json!({"kind":"literal","value":{"type":"Text","value":"007"}})),
        Some(json!({"kind":"resource","id":"unavailable"})),
        None,
    ] {
        let mut changed = complete.clone();
        let fields = changed["body"][0]["inputs"].as_object_mut().unwrap();
        fields.remove("key");
        if let Some(field) = field {
            fields.insert("key".into(), field);
        }
        let bytes = serde_json::to_vec_pretty(&changed).unwrap();
        let OpenedWorkflow::ReadOnly(read_only) = decode(&bytes).unwrap() else {
            panic!("unsupported binding became editable");
        };
        assert_eq!(read_only.original_bytes(), bytes);
    }
    let mut mismatched = complete;
    mismatched["body"][0]["version"] = json!(2);
    let bytes = serde_json::to_vec(&mismatched).unwrap();
    let OpenedWorkflow::ReadOnly(read_only) = decode(&bytes).unwrap() else {
        panic!("unsupported version became editable");
    };
    assert_eq!(read_only.original_bytes(), bytes);
    assert_eq!(
        Action::catalog(
            "data.sort",
            1,
            Bindings {
                inputs: [
                    ("table".into(), Input::Variable(id("table"))),
                    ("columns".into(), Input::Variable(id("key")))
                ]
                .into(),
                outputs: [("table".into(), id("result"))].into()
            }
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        availability("data.lookup", Some(1)),
        Availability::Unsupported
    );
}

#[test]
fn declaring_record_does_not_make_it_a_json_destination() {
    let mut draft = draft();
    let action = Action::catalog(
        "data.parse_json",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("null".into()))].into(),
            outputs: [("value".into(), id("result"))].into(),
        },
    )
    .unwrap();
    let before = draft.to_bytes().unwrap();
    let insertion = Command::InsertActionWithLocals {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 5,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("parse"),
        action,
        variables: vec![variable("result", Scalar::Record, Scope::Local)],
    };
    assert_eq!(draft.dispatch(insertion), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 5);
}

#[test]
fn complete_lookup_rebind_roundtrips_as_one_edit_and_one_undo() {
    fn replace(revision: u64, next: Bindings) -> Command {
        let Action::Catalog(node) = Action::catalog("data.lookup", 1, next).unwrap() else {
            panic!("expected exact Lookup catalog action");
        };
        Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("lookup"),
            binding: Binding::Catalog(node),
        }
    }

    let mut draft = draft();
    draft
        .dispatch(Command::DeclareWorkflowInput {
            workflow: id("flow"),
            revision: 5,
            variable: variable("table_alt", Scalar::DataTable, Scope::Input),
        })
        .unwrap();
    draft
        .dispatch(Command::AddVariable {
            workflow: id("flow"),
            revision: 6,
            variable: variable("result_alt", Scalar::Record, Scope::Local),
        })
        .unwrap();

    draft
        .dispatch(Command::AddVariable {
            workflow: id("flow"),
            revision: 7,
            variable: variable("wrong_result", Scalar::DataTable, Scope::Local),
        })
        .unwrap();

    let original = bindings("table", "key", "result");
    let replacement = bindings("table_alt", "alternate", "result_alt");
    draft.dispatch(command(8, original.clone())).unwrap();
    let before = draft.to_bytes().unwrap();
    let original_state = draft.editor().history_state();

    // A bad third field cannot commit the valid first two fields.
    let query_with_input_destination = bindings("table_alt", "alternate", "key");
    assert_eq!(
        draft.dispatch(replace(9, query_with_input_destination)),
        Err(EditError::InvalidScope)
    );
    // A Record cannot stand in for the table even with the correct direction.
    let query_with_wrong_table_type = bindings("alternate", "alternate", "result_alt");
    assert_eq!(
        draft.dispatch(replace(9, query_with_wrong_table_type)),
        Err(EditError::InvalidBinding)
    );
    let query_with_wrong_output_type = bindings("table_alt", "alternate", "wrong_result");
    assert_eq!(
        draft.dispatch(replace(9, query_with_wrong_output_type)),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), original_state);
    assert_eq!(draft.editor().undo_depth(), 9);

    draft.dispatch(replace(9, replacement.clone())).unwrap();
    let changed_state = draft.editor().history_state();
    let changed = draft.to_bytes().unwrap();
    assert_ne!(changed_state, original_state);
    assert_eq!(draft.editor().document().revision(), 10);
    assert_eq!(draft.editor().undo_depth(), 10);
    draft.dispatch(replace(10, replacement)).unwrap();
    assert_eq!(draft.editor().history_state(), changed_state);
    assert_eq!(draft.editor().undo_depth(), 10);
    assert_eq!(
        draft.dispatch(replace(9, original)),
        Err(EditError::StaleRevision {
            expected: 9,
            actual: 10
        })
    );
    assert_eq!(draft.to_bytes().unwrap(), changed);

    let dir = tempfile::tempdir().unwrap();
    let advanced_copy = dir.path().join("new-refs.lwflow");
    draft.save_as(&advanced_copy).unwrap();
    assert_eq!(std::fs::read(&advanced_copy).unwrap(), changed);
    let OpenedWorkflow::Editable(reopened) = open(&advanced_copy).unwrap() else {
        panic!("saved query should reopen");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
    let snapshot: Value = serde_json::from_slice(&changed).unwrap();
    assert_eq!(
        snapshot["body"][0]["inputs"],
        json!({
            "table":{"kind":"variable","id":"table_alt"},
            "key":{"kind":"variable","id":"alternate"},
        })
    );
    assert_eq!(
        snapshot["body"][0]["outputs"],
        json!({"record":"result_alt"})
    );

    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), original_state);
    assert_eq!(draft.editor().undo_depth(), 9);
    let restored_copy = dir.path().join("restored-refs.lwflow");
    draft.save_as(&restored_copy).unwrap();
    let restored = std::fs::read(restored_copy).unwrap();
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    expected["revision"] = json!(11);
    assert_eq!(
        serde_json::from_slice::<Value>(&restored).unwrap(),
        expected
    );
    assert_eq!(std::fs::read(advanced_copy).unwrap(), changed);
    assert_eq!(
        availability("data.lookup", Some(1)),
        Availability::Unsupported
    );
}

fn lookup_at_compact_wire_limit(source: &WorkflowDraft) -> WorkflowDraft {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    let mut wire: Value = serde_json::from_slice(&source.to_bytes().unwrap()).unwrap();
    wire["name"] = json!("");
    let remaining = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = json!("n".repeat(remaining));
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!("an existing bounded lookup draft must stay editable");
    };
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    draft
}

fn assert_lookup_wire_refusal(mut draft: WorkflowDraft, command: Command) {
    let before = draft.to_bytes().unwrap();
    let editor = draft.editor();
    let history = editor.history_state();
    let doc = editor.document().clone();
    assert_eq!(editor.undo_depth(), 0);
    let mut bare = EditorSession::new(doc.clone());
    bare.dispatch(command.clone())
        .expect("bare Editor has no draft wire");
    assert_eq!(bare.undo_depth(), 1);

    let result = draft.dispatch(command);
    if result.is_ok() {
        assert!(matches!(
            draft.to_bytes(),
            Err(lensweft_editor::workflow::WorkflowError::TooLarge)
        ));
        eprintln!("unguarded Lookup authoring published a draft the exact v1 wire cannot save");
    }
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(draft.editor().document(), &doc);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), before);
}

#[test]
fn lookup_wire_refuses_longer_existing_key_without_changing_the_draft() {
    let mut seed = draft();
    seed.dispatch(command(5, bindings("table", "key", "result")))
        .unwrap();
    let longer = bindings("table", "alternate", "result");
    let Action::Catalog(replacement) = Action::catalog("data.lookup", 1, longer).unwrap() else {
        panic!("expected exact Lookup action");
    };
    let full = Command::SetBinding {
        workflow: id("flow"),
        revision: 6,
        node_id: id("lookup"),
        binding: Binding::Catalog(replacement),
    };
    for change in [edit(6, key("alternate")), full] {
        let mut capped = lookup_at_compact_wire_limit(&seed);
        let before = capped.to_bytes().unwrap();
        capped.dispatch(edit(6, key("key"))).unwrap();
        assert_eq!(
            capped.dispatch(edit(5, key("alternate"))),
            Err(EditError::StaleRevision {
                expected: 5,
                actual: 6
            }),
        );
        assert_eq!(capped.to_bytes().unwrap(), before);
        assert_lookup_wire_refusal(capped, change);
    }

    let previous = seed.to_bytes().unwrap();
    let history = seed.editor().history_state();
    seed.dispatch(edit(6, key("alternate"))).unwrap();
    let bytes = seed.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the bounded replacement must stay editable");
    };
    assert_eq!(lookup_key(&reopened), id("alternate"));
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let mut expected: Value = serde_json::from_slice(&previous).unwrap();
    expected["revision"] = json!(7);
    expected["body"][0]["inputs"]["key"]["id"] = json!("alternate");
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);

    seed.dispatch(Command::Undo).unwrap();
    let mut expected: Value = serde_json::from_slice(&previous).unwrap();
    expected["revision"] = json!(8);
    assert_eq!(
        serde_json::from_slice::<Value>(&seed.to_bytes().unwrap()).unwrap(),
        expected
    );
    assert_eq!(seed.editor().history_state(), history);
}

#[test]
fn lookup_wire_refuses_insert_and_does_not_publish_a_new_local() {
    let selected = bindings("table", "key", "result");
    let with_local = command(5, selected.clone());
    assert_lookup_wire_refusal(lookup_at_compact_wire_limit(&draft()), with_local.clone());

    let mut seed = draft();
    seed.dispatch(Command::AddVariable {
        workflow: id("flow"),
        revision: 5,
        variable: variable("result", Scalar::Record, Scope::Local),
    })
    .unwrap();
    let existing = Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 6,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("lookup"),
        action: Action::catalog("data.lookup", 1, selected).unwrap(),
    };
    assert_lookup_wire_refusal(lookup_at_compact_wire_limit(&seed), existing);

    let mut small = draft();
    let stable = small.editor().history_state();
    small.dispatch(with_local).unwrap();
    assert_eq!(small.editor().undo_depth(), 6);
    assert_eq!(
        small.editor().document().variables().last().unwrap().id,
        id("result")
    );
    assert_eq!(lookup_key(&small), id("key"));
    small.dispatch(Command::Undo).unwrap();
    assert_eq!(small.editor().history_state(), stable);
    assert!(small.editor().document().body().is_empty());
    assert_eq!(small.editor().document().variables().len(), 5);
}
