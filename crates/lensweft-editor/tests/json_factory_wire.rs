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
