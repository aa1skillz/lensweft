//! Saved Sanitize Filename destination only; no transform or runtime is invoked.

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Binding, Change, Command, EditError, EditorSession, Id, Input,
};
use serde_json::{json, Value};

const ACTION: &str = "text.sanitize_filename";
const OLD: &str = "a";
const NEXT: &str = "longer";
const GROWTH: usize = NEXT.len() - OLD.len();

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn read(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("canonical inert Sanitize Filename fixture must be editable");
    };
    draft
}

fn fixture(compact_len: usize) -> WorkflowDraft {
    let mut wire = json!({
        "schema_version":1, "workflow_id":"sanitize_wire", "name":"", "revision":7,
        "layout":{"positions":{}}, "resources":[], "subflows":[],
        "variables":[
            {"id":OLD,"name":"Nom","type":"Text","scope":"local"},
            {"id":NEXT,"name":"Nom","type":"Text","scope":"output"},
            {"id":"input_only","name":"Nom","type":"Text","scope":"input"},
            {"id":"wrong_type","name":"Nom","type":"Boolean","scope":"local"}
        ],
        "body":[
            {"id":"sanitize","kind":"action","action":ACTION,"version":1,
             "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  e\u{301}/0007  "}}},
             "outputs":{"name":OLD}},
            {"id":"prior","kind":"action","action":"system.log","version":1,
             "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"one"}}},
             "outputs":{}}
        ]
    });
    let prefix = serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = json!("p".repeat(compact_len - prefix));
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), compact_len);
    let draft = read(&bytes);
    let encoded = draft.to_bytes().unwrap();
    let decoded: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded, wire);
    assert_eq!(serde_json::to_vec(&decoded).unwrap().len(), compact_len);
    draft
}

fn field(revision: u64, version: u32, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("sanitize_wire"),
        revision,
        node_id: id("sanitize"),
        binding: Binding::Field {
            action: ACTION.into(),
            version,
            change,
        },
    }
}

fn output(key: &str, value: Option<&str>) -> Change {
    Change::Output {
        key: key.into(),
        value: value.map(id),
    }
}

#[test]
fn saved_sanitize_output_refuses_one_byte_overflow_before_publication() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES - GROWTH + 1);
    let original: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let original_history = draft.editor().history_state();
    draft
        .dispatch(Command::SetBinding {
            workflow: id("sanitize_wire"),
            revision: 7,
            node_id: id("prior"),
            binding: Binding::LogMessage("two".into()),
        })
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let previous = draft.editor().document().clone();
    let history = draft.editor().history_state();
    assert_eq!(previous.revision(), 8);
    assert_eq!(draft.editor().undo_depth(), 1);
    let change = field(8, 1, output("name", Some(NEXT)));

    let mut projected: Value = serde_json::from_slice(&before).unwrap();
    projected["revision"] = json!(9);
    projected["body"][0]["outputs"]["name"] = json!(NEXT);
    assert_eq!(
        serde_json::to_vec(&projected).unwrap().len(),
        MAX_WORKFLOW_BYTES + 1
    );

    // Same authoring command is valid without enclosing persisted metadata.
    let mut bare = EditorSession::new(previous.clone());
    bare.dispatch(change.clone()).unwrap();
    assert_eq!(bare.document().revision(), 9);
    assert_eq!(bare.undo_depth(), 1);

    let actual = draft.dispatch_with_diagnostic(change);
    if actual.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        assert_eq!(draft.editor().document().revision(), 9);
        assert_eq!(draft.editor().undo_depth(), 2);
        eprintln!("stock accepted exact saved out.name but the canonical encoder refused it");
    }
    assert_eq!(actual, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document(), &previous);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);

    draft.dispatch(Command::Undo).unwrap();
    let mut undone = original;
    undone["revision"] = json!(9);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        undone
    );
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_sanitize_output_fits_exactly_reopens_noops_and_undoes_once() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES - GROWTH);
    let original: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let original_history = draft.editor().history_state();

    draft
        .dispatch_with_diagnostic(field(7, 1, output("name", Some(NEXT))))
        .unwrap();
    let saved = draft.to_bytes().unwrap();
    let mut expected = original.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["name"] = json!(NEXT);
    assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);
    let reopened = read(&saved);
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    assert_eq!(reopened.editor().undo_depth(), 0);

    let current_history = draft.editor().history_state();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft
        .dispatch_with_diagnostic(field(8, 1, output("name", Some(NEXT))))
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap(), saved);
    assert_eq!(draft.editor().history_state(), current_history);
    assert_eq!(draft.editor().undo_depth(), 1);

    draft.dispatch(Command::Undo).unwrap();
    let mut undone = original;
    undone["revision"] = json!(9);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        undone
    );
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_sanitize_output_does_not_reclassify_invalid_references_or_stale_revision() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES);
    let bytes = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let rejections = [
        (
            field(7, 2, output("name", Some(NEXT))),
            EditError::InvalidBinding,
        ),
        (
            field(7, 1, output("text", Some(NEXT))),
            EditError::InvalidBinding,
        ),
        (field(7, 1, output("name", None)), EditError::InvalidBinding),
        (
            field(7, 1, output("name", Some("missing"))),
            EditError::InvalidScope,
        ),
        (
            field(7, 1, output("name", Some("input_only"))),
            EditError::InvalidScope,
        ),
        (
            field(7, 1, output("name", Some("wrong_type"))),
            EditError::InvalidBinding,
        ),
        (
            field(
                7,
                1,
                Change::Input {
                    key: "name".into(),
                    value: Some(Input::Text("inert".into())),
                },
            ),
            EditError::InvalidBinding,
        ),
    ];
    for (command, error) in rejections {
        assert_eq!(
            draft.dispatch_with_diagnostic(command),
            Err(DraftEditError::Edit(error))
        );
    }
    assert!(matches!(
        draft.dispatch_with_diagnostic(field(6, 1, output("name", Some(NEXT)))),
        Err(DraftEditError::Edit(EditError::StaleRevision { .. }))
    ));
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}
