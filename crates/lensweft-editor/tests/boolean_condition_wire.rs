//! Existing literal If Properties toggles must leave a saveable draft.
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Binding, Command, EditError, EditorSession, Id, Node,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn fixture(revision: u64, condition: bool, headroom: usize) -> WorkflowDraft {
    let mut value = json!({
        "schema_version":1, "workflow_id":"boolean_wire", "name":"Synthetic If",
        "revision":revision, "resources":[], "subflows":[],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
        "variables":[],
        "body":[
            {"kind":"if","id":"conditional","condition":{"kind":"literal","value":{"type":"Boolean","value":condition}},"then":[],"else":[]},
            {"kind":"action","id":"log","action":"system.log","version":1,
             "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"synthetic"}}},"outputs":{}}
        ]
    });
    let framing = serde_json::to_vec(&value).unwrap().len() - 1;
    value["layout"]["groups"][0]["name"] =
        json!("p".repeat(MAX_WORKFLOW_BYTES - framing - headroom));
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES - headroom);
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!("canonical bounded Boolean fixture must open");
    };
    draft
}

fn set(node: &str, revision: u64, condition: bool) -> Command {
    Command::SetBinding {
        workflow: id("boolean_wire"),
        revision,
        node_id: id(node),
        binding: Binding::Condition(condition),
    }
}

fn condition(draft: &WorkflowDraft) -> bool {
    let Some(Node::If { condition, .. }) = draft.editor().document().body().first() else {
        panic!("only the exact authored root If is asserted");
    };
    *condition
}

fn assert_refused_without_publication(revision: u64) {
    let mut draft = fixture(revision, true, 0);
    let before = draft.to_bytes().unwrap();
    assert_eq!(before.len(), MAX_WORKFLOW_BYTES);
    let original_history = draft.editor().history_state();
    let result = draft.dispatch_with_diagnostic(set("conditional", revision, false));
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        assert!(!condition(&draft));
        assert_eq!(draft.editor().undo_depth(), 1);
        eprintln!("stock toggle published an unsaveable explicit false at revision {revision}");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert!(condition(&draft));
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 0);
}
#[test]
fn exact_limit_if_toggle_refuses_before_publishing() {
    assert_refused_without_publication(7);
}

#[test]
fn if_toggle_refuses_when_revision_also_grows_one_digit() {
    assert_refused_without_publication(9);
}

#[test]
fn exact_fit_false_remains_explicit_on_disk_and_undo_restores_true() {
    let mut draft = fixture(7, true, 1);
    let original_history = draft.editor().history_state();
    let before = draft.to_bytes().unwrap();
    draft.dispatch(set("conditional", 7, false)).unwrap();
    assert!(!condition(&draft));
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    expected["revision"] = json!(8);
    expected["body"][0]["condition"]["value"]["value"] = json!(false);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("if.lwflow");
    draft.save_as(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&path).unwrap() else {
        panic!("persisted explicit false must reopen");
    };
    assert!(!condition(&reopened));
    assert_eq!(reopened.editor().undo_depth(), 0);
    let current = draft.editor().history_state();
    draft.dispatch(set("conditional", 8, false)).unwrap();
    assert_eq!(draft.editor().history_state(), current);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert!(condition(&draft));
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.editor().history_state(), original_history);
}

#[test]
fn wrong_kind_and_stale_target_remain_distinct_from_wire_refusal() {
    let mut draft = fixture(7, true, 0);
    let baseline = draft.to_bytes().unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(set("log", 7, false)),
        Err(DraftEditError::Edit(EditError::InvalidBinding))
    );
    assert!(matches!(
        draft.dispatch_with_diagnostic(set("conditional", 6, false)),
        Err(DraftEditError::Edit(EditError::StaleRevision { .. }))
    ));
    assert_eq!(draft.to_bytes().unwrap(), baseline);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn bare_editor_is_not_a_persisted_workspace() {
    let draft = fixture(7, true, 0);
    let mut editor = EditorSession::new(draft.editor().document().clone());
    editor.dispatch(set("conditional", 7, false)).unwrap();
    assert!(matches!(
        editor.document().body().first(),
        Some(Node::If {
            condition: false,
            ..
        })
    ));
    assert_eq!(editor.undo_depth(), 1);
}
