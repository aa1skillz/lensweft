//! Verify the real, bounded workflow wire before an authoring mutation is published.

use lensweft_editor::{
    workflow::{
        decode, JsonLiteral, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn editor() -> EditorSession {
    EditorSession::new(
        WorkflowDocument::with_variables(
            id("json_wire_probe"),
            1,
            vec![],
            vec![Variable {
                id: id("out"),
                name: "Existing JSON output".into(),
                scope: Scope::Output,
                ty: Scalar::Json,
            }],
        )
        .unwrap(),
    )
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("json_wire_probe"),
            revision: 1,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("new_action"),
        action,
    }
}

fn oversized_escaped_field() -> String {
    // Raw Text is smaller than the limit; escaping plus the surrounding wire
    // crosses it. A raw length comparison alone cannot enforce this boundary.
    String::from_utf8(vec![b'"'; MAX_WORKFLOW_BYTES / 2]).unwrap()
}

fn parse_action(text: String) -> Action {
    Action::catalog(
        "data.parse_json",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text(text))].into(),
            outputs: [("value".into(), id("out"))].into(),
        },
    )
    .unwrap()
}

fn assert_rejected_without_edit(action: Action) {
    let mut draft = WorkflowDraft::new("Bounded synthetic JSON authoring", editor());
    let previous = draft.to_bytes().unwrap();
    assert_eq!(
        draft.dispatch(insert(action)),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.editor().document().revision(), 1);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), previous);
}

#[test]
fn workflow_parse_json_insert_checks_encoded_wire_before_mutation() {
    assert_rejected_without_edit(parse_action(oversized_escaped_field()));
}

#[test]
fn workflow_extract_json_insert_keeps_existing_encoded_wire_refusal() {
    let extract = Action::catalog(
        "data.extract_json",
        1,
        Bindings {
            inputs: [
                (
                    "value".into(),
                    Input::Json(JsonLiteral::parse("null").unwrap()),
                ),
                ("path".into(), Input::Text(oversized_escaped_field())),
            ]
            .into(),
            outputs: [("value".into(), id("out"))].into(),
        },
    )
    .unwrap();
    assert_rejected_without_edit(extract);
}

#[test]
fn workflow_parse_keeps_opaque_text_roundtrip_and_bare_editor_unchanged() {
    let mut bare = editor();
    bare.dispatch(insert(parse_action(oversized_escaped_field())))
        .expect("a bare EditorSession does not persist Parse JSON");
    assert_eq!(bare.undo_depth(), 1);

    let mut draft = WorkflowDraft::new("Bounded synthetic JSON authoring", editor());
    let literal = "  { not JSON Đơn \n  ";
    draft
        .dispatch(insert(parse_action(literal.into())))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("bounded opaque Text must round-trip as editable");
    };
    assert_eq!(
        reopened.editor().document().body(),
        draft.editor().document().body()
    );
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    draft.dispatch(Command::Undo).unwrap();
    assert!(draft.editor().document().body().is_empty());
    assert_eq!(draft.editor().undo_depth(), 0);
}

fn set_parse_text(revision: u64, text: String) -> Command {
    Command::SetBinding {
        workflow: id("json_wire_probe"),
        revision,
        node_id: id("new_action"),
        binding: Binding::Field {
            action: "data.parse_json".into(),
            version: 1,
            change: Change::Input {
                key: "text".into(),
                value: Some(Input::Text(text)),
            },
        },
    }
}

#[test]
fn workflow_parse_json_saved_literal_rejects_wire_overflow_atomically() {
    const NAME: &str = "Bounded saved Parse JSON text";
    const INITIAL: &str = "{}";
    let mut bare = editor();
    bare.dispatch(insert(parse_action(INITIAL.into()))).unwrap();
    bare.dispatch(set_parse_text(2, oversized_escaped_field()))
        .expect("bare EditorSession keeps its non-persisting behavior");
    assert_eq!(bare.undo_depth(), 2);
    assert!(matches!(
        WorkflowDraft::new(NAME, bare).to_bytes(),
        Err(WorkflowError::TooLarge)
    ));

    let mut draft = WorkflowDraft::new(NAME, editor());
    draft
        .dispatch(insert(parse_action(INITIAL.into())))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch(set_parse_text(2, oversized_escaped_field())),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.editor().document().revision(), 2);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(draft.to_bytes().unwrap(), before);

    // A refusal must not poison the next ordinary opaque authoring edit.
    let literal = "  0007 Đơn \n  ";
    draft.dispatch(set_parse_text(2, literal.into())).unwrap();
    let after = draft.to_bytes().unwrap();
    assert_eq!(draft.editor().document().revision(), 3);
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_ne!(draft.editor().history_state(), history);
    let value: serde_json::Value = serde_json::from_slice(&after).unwrap();
    assert_eq!(
        value["body"][0]["inputs"]["text"]["value"]["value"],
        literal
    );
    assert_eq!(value["body"][0]["outputs"]["value"], "out");
    let OpenedWorkflow::Editable(reopened) = decode(&after).unwrap() else {
        panic!("ordinary opaque Parse JSON Text must remain editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), after);

    let edited_history = draft.editor().history_state();
    draft.dispatch(set_parse_text(3, literal.into())).unwrap();
    assert_eq!(draft.editor().history_state(), edited_history);
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(draft.to_bytes().unwrap(), after);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
    let restored: serde_json::Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored["body"][0]["inputs"]["text"]["value"]["value"],
        INITIAL
    );
    assert_eq!(restored["body"][0]["outputs"]["value"], "out");
}

fn map_editor() -> EditorSession {
    let variables = [
        ("source_table", Scope::Input, Scalar::DataTable),
        ("column_mapping", Scope::Input, Scalar::Record),
        ("local_table", Scope::Local, Scalar::DataTable),
        ("output_table", Scope::Output, Scalar::DataTable),
    ]
    .map(|(key, scope, ty)| Variable {
        id: id(key),
        name: key.into(),
        scope,
        ty,
    });
    EditorSession::new(
        WorkflowDocument::with_variables(id("json_wire_probe"), 1, vec![], variables.into())
            .unwrap(),
    )
}

fn map_action(destination: &str) -> Action {
    Action::catalog(
        "data.map_columns",
        1,
        Bindings {
            inputs: [
                ("table".into(), Input::Variable(id("source_table"))),
                ("mapping".into(), Input::Variable(id("column_mapping"))),
            ]
            .into(),
            outputs: [("table".into(), id(destination))].into(),
        },
    )
    .unwrap()
}

#[test]
fn workflow_map_insert_refuses_full_wire_before_revision_or_undo_changes() {
    // No large Map input is possible: all three fields reference declarations.
    // Start instead from a valid, byte-exact compact draft at the existing cap.
    let seed = WorkflowDraft::new("n", map_editor()).to_bytes().unwrap();
    let mut wire: serde_json::Value = serde_json::from_slice(&seed).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
    let fixture = serde_json::to_vec(&wire).unwrap();
    assert_eq!(fixture.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&fixture).unwrap() else {
        panic!("a compact fixture already at the workflow cap must remain editable");
    };
    let bytes = draft.to_bytes().unwrap();
    assert_eq!(bytes, fixture);
    let history = draft.editor().history_state();
    let result = draft.dispatch(insert(map_action("output_table")));
    if result.is_ok() {
        assert!(matches!(
            draft.to_bytes(),
            Err(lensweft_editor::workflow::WorkflowError::TooLarge)
        ));
        eprintln!("unguarded Map Insert published an edit which exact v1 wire cannot save");
    }
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(draft.editor().document().revision(), 1);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert!(draft.editor().document().body().is_empty());
    assert_eq!(draft.to_bytes().unwrap(), bytes);
}

#[test]
fn workflow_map_insert_keeps_same_key_directions_reopen_undo_and_bare_editor() {
    for destination in ["local_table", "output_table"] {
        let mut draft = WorkflowDraft::new("Small Map authoring", map_editor());
        draft.dispatch(insert(map_action(destination))).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("bounded Map draft must reopen as editable");
        };
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let action = &wire["body"][0];
        assert_eq!(action["inputs"]["table"]["id"], "source_table");
        assert_eq!(action["inputs"]["mapping"]["id"], "column_mapping");
        assert_eq!(action["outputs"]["table"], destination);
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(
            reopened.editor().document().variables(),
            draft.editor().document().variables()
        );
        draft.dispatch(Command::Undo).unwrap();
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    let mut bare = map_editor();
    bare.dispatch(insert(map_action("output_table")))
        .expect("bare EditorSession does not persist Map Columns");
    assert_eq!(bare.undo_depth(), 1);
}

fn map_binding_command(revision: u64, binding: Binding) -> Command {
    Command::SetBinding {
        workflow: id("json_wire_probe"),
        revision,
        node_id: id("new_action"),
        binding,
    }
}

fn map_output(destination: &str) -> Binding {
    Binding::Field {
        action: "data.map_columns".into(),
        version: 1,
        change: Change::Output {
            key: "table".into(),
            value: Some(id(destination)),
        },
    }
}

#[test]
fn workflow_map_rebind_refuses_unsavable_growth_without_mutation() {
    let mut seed = WorkflowDraft::new("n", map_editor());
    seed.dispatch(insert(map_action("local_table"))).unwrap();
    let mut wire: serde_json::Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let Action::Catalog(replacement) = map_action("output_table") else {
        panic!("expected a catalog action");
    };

    // Both API forms of an existing Map edit can otherwise publish the same
    // one-byte-longer, correctly scoped destination before Save refuses it.
    for binding in [map_output("output_table"), Binding::Catalog(replacement)] {
        let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
            panic!("existing full Map draft must remain editable");
        };
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        let history = draft.editor().history_state();
        let mut bare = EditorSession::new(draft.editor().document().clone());
        let edit = map_binding_command(2, binding);
        bare.dispatch(edit.clone())
            .expect("the bare editor has no draft wire");
        assert_eq!(bare.undo_depth(), 1);

        // Same ID is a no-op, and stale guards take priority over byte capacity.
        draft
            .dispatch(map_binding_command(2, map_output("local_table")))
            .unwrap();
        assert_eq!(
            draft.dispatch(map_binding_command(1, map_output("output_table"))),
            Err(EditError::StaleRevision {
                expected: 1,
                actual: 2
            }),
        );
        let result = draft.dispatch(edit);
        if result.is_ok() {
            assert!(matches!(
                draft.to_bytes(),
                Err(lensweft_editor::workflow::WorkflowError::TooLarge)
            ));
            eprintln!("unguarded Map rebind published a draft the exact v1 wire cannot save");
        }
        assert_eq!(result, Err(EditError::InvalidBinding));
        assert_eq!(draft.editor().document().revision(), 2);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        assert_eq!(draft.dispatch(Command::Undo), Err(EditError::NothingToUndo));
    }
}

#[test]
fn workflow_map_rebind_keeps_other_directions_reopen_and_one_undo() {
    let mut draft = WorkflowDraft::new("Small Map draft", map_editor());
    draft.dispatch(insert(map_action("local_table"))).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let original_history = draft.editor().history_state();
    draft
        .dispatch(map_binding_command(2, map_output("output_table")))
        .unwrap();
    let saved = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
        panic!("the bounded edit must reopen as editable");
    };
    let mut expected = original.clone();
    expected["revision"] = serde_json::json!(3);
    expected["body"][0]["outputs"]["table"] = serde_json::json!("output_table");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
        expected
    );
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    assert_eq!(draft.editor().undo_depth(), 2);
    draft.dispatch(Command::Undo).unwrap();
    let mut restored = original;
    restored["revision"] = serde_json::json!(4);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&draft.to_bytes().unwrap()).unwrap(),
        restored,
    );
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 1);
}
