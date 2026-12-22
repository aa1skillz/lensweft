//! Persisted-wire preflight for existing saved Split v1 in.delimiter only.

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Binding, Change, Command, EditError, EditorSession, Id, Input,
};
use serde_json::{json, Value};

const ACTION: &str = "text.split";
const WORKFLOW: &str = "split_delimiter_wire";
const OLD: &str = "a";
const NEXT: &str = "delimiter_next";
const OPAQUE: &str = " \tĐỗ\r\n | ";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("saved Split delimiter fixture must remain editable");
    };
    draft
}

fn seed() -> Value {
    json!({
        "schema_version":1, "workflow_id":WORKFLOW, "name":"", "revision":7,
        "layout":{"positions":{}}, "resources":[], "subflows":[],
        "variables":[
            {"id":OLD,"name":"Same","type":"Text","scope":"input"},
            {"id":NEXT,"name":"Same","type":"Text","scope":"input"},
            {"id":"local_text","name":"Same","type":"Text","scope":"local"},
            {"id":"parts","name":"Parts","type":"List","scope":"output"}
        ],
        "body":[
            {"id":"split","kind":"action","action":ACTION,"version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"  e\u{301}/0007  "}},
                    "delimiter":{"kind":"variable","id":OLD}
                },
                "outputs":{"parts":"parts"}},
            {"id":"prior","kind":"action","action":"system.log","version":1,
                "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"one"}}},
                "outputs":{}}
        ]
    })
}

fn len(wire: &Value) -> usize {
    serde_json::to_vec(wire).unwrap().len()
}

fn projected(mut wire: Value, revision: u64, delimiter: Value) -> Value {
    wire["revision"] = json!(revision);
    wire["body"][0]["inputs"]["delimiter"] = delimiter;
    wire
}

fn fixture(wire_len: usize) -> WorkflowDraft {
    let mut wire = seed();
    wire["name"] = json!("p".repeat(wire_len - len(&wire)));
    let draft = reopen(&serde_json::to_vec(&wire).unwrap());
    let saved = draft.to_bytes().unwrap();
    let decoded: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(decoded, wire);
    assert_eq!(len(&decoded), wire_len);
    draft
}

fn field(revision: u64, version: u32, change: Change) -> Command {
    Command::SetBinding {
        workflow: id(WORKFLOW),
        revision,
        node_id: id("split"),
        binding: Binding::Field {
            action: ACTION.into(),
            version,
            change,
        },
    }
}

fn delimiter(value: Option<Input>) -> Change {
    Change::Input {
        key: "delimiter".into(),
        value,
    }
}

fn replacements() -> [(Input, Value); 2] {
    [
        (
            Input::Variable(id(NEXT)),
            json!({"kind":"variable","id":NEXT}),
        ),
        (
            Input::Text(OPAQUE.into()),
            json!({"kind":"literal","value":{"type":"Text","value":OPAQUE}}),
        ),
    ]
}

fn growth(binding: &Value) -> usize {
    let proposed = len(&projected(seed(), 8, binding.clone()));
    let initial = len(&seed());
    assert!(proposed > initial);
    proposed - initial
}

fn assert_overflow(input: Input, binding: Value) {
    let mut draft = fixture(MAX_WORKFLOW_BYTES - growth(&binding) + 1);
    draft
        .dispatch(Command::SetBinding {
            workflow: id(WORKFLOW),
            revision: 7,
            node_id: id("prior"),
            binding: Binding::LogMessage("two".into()),
        })
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let document = draft.editor().document().clone();
    let history = draft.editor().history_state();
    assert_eq!(document.revision(), 8);
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(
        len(&projected(
            serde_json::from_slice(&before).unwrap(),
            9,
            binding
        )),
        MAX_WORKFLOW_BYTES + 1
    );

    let command = field(8, 1, delimiter(Some(input)));
    let mut bare = EditorSession::new(document.clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.document().revision(), 9);
    assert_eq!(bare.undo_depth(), 1);

    let result = draft.dispatch_with_diagnostic(command);
    if result.is_ok() {
        assert_eq!(draft.editor().document(), bare.document());
        assert_eq!(draft.editor().undo_depth(), 2);
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("stock accepted saved Split in.delimiter but the canonical encoder refused it");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document(), &document);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn saved_split_delimiter_refuses_reference_overflow_before_publication() {
    let [(input, binding), _] = replacements();
    assert_overflow(input, binding);
}

#[test]
fn saved_split_delimiter_refuses_literal_overflow_before_publication() {
    let [_, (input, binding)] = replacements();
    assert_overflow(input, binding);
}

#[test]
fn saved_split_delimiter_exact_fit_preserves_siblings_reopens_and_undoes_once() {
    for (input, binding) in replacements() {
        let mut draft = fixture(MAX_WORKFLOW_BYTES - growth(&binding));
        let before = draft.to_bytes().unwrap();
        let initial_history = draft.editor().history_state();
        draft
            .dispatch_with_diagnostic(field(7, 1, delimiter(Some(input.clone()))))
            .unwrap();
        let saved = draft.to_bytes().unwrap();
        assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            projected(serde_json::from_slice(&before).unwrap(), 8, binding)
        );
        let read = reopen(&saved);
        assert_eq!(read.to_bytes().unwrap(), saved);
        assert_eq!(read.editor().undo_depth(), 0);
        assert_eq!(draft.editor().undo_depth(), 1);

        let history = draft.editor().history_state();
        draft
            .dispatch_with_diagnostic(field(8, 1, delimiter(Some(input))))
            .unwrap();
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
}

#[test]
fn saved_split_delimiter_keeps_missing_wrong_role_scope_version_and_stale_refusals() {
    let mut draft = fixture(MAX_WORKFLOW_BYTES);
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    for (command, error) in [
        (field(7, 1, delimiter(None)), EditError::InvalidBinding),
        (
            field(7, 1, delimiter(Some(Input::Text(String::new())))),
            EditError::InvalidBinding,
        ),
        (
            field(7, 1, delimiter(Some(Input::Boolean(false)))),
            EditError::InvalidBinding,
        ),
        (
            field(7, 1, delimiter(Some(Input::Variable(id("local_text"))))),
            EditError::InvalidScope,
        ),
        (
            field(7, 1, delimiter(Some(Input::Variable(id("missing"))))),
            EditError::InvalidScope,
        ),
        (
            field(7, 2, delimiter(Some(Input::Variable(id(NEXT))))),
            EditError::InvalidBinding,
        ),
        (
            field(
                7,
                1,
                Change::Output {
                    key: "delimiter".into(),
                    value: Some(id("parts")),
                },
            ),
            EditError::InvalidBinding,
        ),
        (
            field(6, 1, delimiter(Some(Input::Variable(id(NEXT))))),
            EditError::StaleRevision {
                expected: 6,
                actual: 7,
            },
        ),
    ] {
        assert_eq!(
            draft.dispatch_with_diagnostic(command),
            Err(DraftEditError::Edit(error))
        );
    }
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}
