//! Causal persisted-wire characterization of the existing Split Edit All command.

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Command, EditorSession, Id, Input,
};
use serde_json::{json, Value};

const OLD_SOURCE: &str = "  before e\u{301}  ";
const NEXT_SOURCE: &str = "  second e\u{301}  ";
const OLD_OUTPUT: &str = "a";
const NEXT_OUTPUT: &str = "long_parts";
const GROWTH: usize = NEXT_OUTPUT.len() - OLD_OUTPUT.len();

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the incumbent Split v1 action must reopen as editable");
    };
    draft
}

fn fixture(len: usize) -> WorkflowDraft {
    assert_eq!(OLD_SOURCE.len(), NEXT_SOURCE.len());
    let mut wire = json!({
        "schema_version":1, "workflow_id":"split_whole_wire", "name":"", "revision":7,
        "layout":{"positions":{}}, "resources":[], "subflows":[],
        "variables":[
            {"id":OLD_OUTPUT,"name":"Same","type":"List","scope":"local"},
            {"id":NEXT_OUTPUT,"name":"Same","type":"List","scope":"output"},
            {"id":"separator","name":"Separator","type":"Text","scope":"input"}
        ],
        "body":[
            {"id":"split","kind":"action","action":"text.split","version":1,
             "inputs":{
                 "text":{"kind":"literal","value":{"type":"Text","value":OLD_SOURCE}},
                 "delimiter":{"kind":"variable","id":"separator"}
             },
             "outputs":{"parts":OLD_OUTPUT}},
            {"id":"prior","kind":"action","action":"system.log","version":1,
             "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"one"}}},
             "outputs":{}}
        ]
    });
    let prefix = serde_json::to_vec(&wire).unwrap().len();
    wire["name"] = json!("x".repeat(len - prefix));
    let draft = reopen(&serde_json::to_vec(&wire).unwrap());
    let canonical: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(canonical, wire);
    assert_eq!(serde_json::to_vec(&canonical).unwrap().len(), len);
    draft
}

fn whole(revision: u64) -> Command {
    let bindings = Bindings {
        inputs: [
            ("text".into(), Input::Text(NEXT_SOURCE.into())),
            ("delimiter".into(), Input::Variable(id("separator"))),
        ]
        .into(),
        outputs: [("parts".into(), id(NEXT_OUTPUT))].into(),
    };
    let Action::Catalog(node) = Action::catalog("text.split", 1, bindings).unwrap() else {
        panic!("the ordinary Split factory must construct the existing Catalog node");
    };
    Command::SetBinding {
        workflow: id("split_whole_wire"),
        revision,
        node_id: id("split"),
        binding: Binding::Catalog(node),
    }
}

fn expected(original: &[u8], revision: u64) -> Value {
    let mut wire: Value = serde_json::from_slice(original).unwrap();
    wire["revision"] = json!(revision);
    wire["body"][0]["inputs"]["text"]["value"]["value"] = json!(NEXT_SOURCE);
    wire["body"][0]["outputs"]["parts"] = json!(NEXT_OUTPUT);
    wire
}

#[test]
fn saved_split_edit_all_refuses_one_byte_overflow_before_either_change_is_published() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES - GROWTH + 1);
    draft
        .dispatch(Command::SetBinding {
            workflow: id("split_whole_wire"),
            revision: 7,
            node_id: id("prior"),
            binding: Binding::LogMessage("two".into()),
        })
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let document = draft.editor().document().clone();
    assert_eq!(document.revision(), 8);
    assert_eq!(draft.editor().undo_depth(), 1);
    let projected = expected(&before, 9);
    assert_eq!(
        serde_json::to_vec(&projected).unwrap().len(),
        MAX_WORKFLOW_BYTES + 1
    );

    let command = whole(8);
    let mut bare = EditorSession::new(document.clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.document().revision(), 9);
    assert_eq!(bare.undo_depth(), 1);

    let result = draft.dispatch_with_diagnostic(command);
    if result.is_ok() {
        assert_eq!(draft.editor().document(), bare.document());
        assert_eq!(draft.editor().undo_depth(), 2);
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!(
            "stock published both Split Edit All changes, but the canonical encoder refused them"
        );
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.editor().document(), &document);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(draft.to_bytes().unwrap(), before);
}

#[test]
fn saved_split_edit_all_keeps_exact_fit_reopen_and_one_undo_for_both_changes() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES - GROWTH);
    let before = draft.to_bytes().unwrap();
    let initial_history = draft.editor().history_state();
    draft.dispatch_with_diagnostic(whole(7)).unwrap();
    let saved = draft.to_bytes().unwrap();
    assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap(),
        expected(&before, 8)
    );
    let reopened = reopen(&saved);
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    assert_eq!(reopened.editor().undo_depth(), 0);
    let history = draft.editor().history_state();
    assert_eq!(draft.editor().undo_depth(), 1);

    draft.dispatch_with_diagnostic(whole(8)).unwrap();
    assert_eq!(draft.to_bytes().unwrap(), saved);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);

    draft.dispatch(Command::Undo).unwrap();
    let mut undone: Value = serde_json::from_slice(&before).unwrap();
    undone["revision"] = json!(9);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        undone
    );
    assert_eq!(draft.editor().history_state(), initial_history);
    assert_eq!(draft.editor().undo_depth(), 0);
}
