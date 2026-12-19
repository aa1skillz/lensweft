//! Wait v2 proposal for authoring only. No scheduling, clock, or real file I/O.

use lensweft_catalog::{
    availability, resolve, Availability, SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION as V2,
};
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, DurationLiteral, OpenedWorkflow, WaitDurationMillis, WorkflowDraft,
        MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Node, WorkflowDocument,
};
use serde_json::{json, Value};

const REV: u64 = 7;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn millis(value: u32) -> Input {
    Input::Duration(DurationLiteral::from_millis(
        WaitDurationMillis::new(value).unwrap(),
    ))
}

fn wait(input: Input) -> Result<Action, EditError> {
    Action::catalog(
        SYSTEM_WAIT_ID,
        V2,
        Bindings {
            inputs: [("duration".into(), input)].into(),
            ..Bindings::default()
        },
    )
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Synthetic Wait",
        EditorSession::new(WorkflowDocument::new(id("workflow"), REV, vec![]).unwrap()),
    )
}

fn insert(left: Option<Id>, revision: u64, node_id: &str, action: Action) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("workflow"),
            revision,
            scope: vec![],
            left,
            right: None,
        },
        node_id: id(node_id),
        action,
    }
}

fn update(revision: u64, version: u32, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("workflow"),
        revision,
        node_id: id("wait_a"),
        binding: Binding::Field {
            action: SYSTEM_WAIT_ID.into(),
            version,
            change,
        },
    }
}

fn change(input: Option<Input>) -> Change {
    Change::Input {
        key: "duration".into(),
        value: input,
    }
}

fn snapshot(draft: &WorkflowDraft) -> (Vec<u8>, u64, usize) {
    (
        draft.to_bytes().unwrap(),
        draft.editor().document().revision(),
        draft.editor().undo_depth(),
    )
}

fn reopened(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(reopened) = decode(bytes).unwrap() else {
        panic!("approved Wait profile should be structurally editable")
    };
    reopened
}

fn action_wire(draft: &WorkflowDraft) -> Value {
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    wire["body"][0].clone()
}

#[test]
fn wait_milliseconds_insert_edit_reopen_and_one_undo_preserve_exact_wire() {
    assert!(resolve(SYSTEM_WAIT_ID, Some(1)).is_ok());
    assert_eq!(
        availability(SYSTEM_WAIT_ID, Some(V2)),
        Availability::Unsupported
    );
    let mut draft = draft();
    draft
        .dispatch(insert(None, REV, "wait_a", wait(millis(0)).unwrap()))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(
        action_wire(&draft),
        json!({
            "id":"wait_a","kind":"action","action":"system.wait","version":2,
            "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":0}}},
            "outputs":{}
        })
    );
    let inserted = snapshot(&draft);
    draft
        .dispatch(update(REV + 1, V2, change(Some(millis(0)))))
        .unwrap();
    assert_eq!(snapshot(&draft), inserted);
    draft
        .dispatch(update(REV + 1, V2, change(Some(millis(86_400_000)))))
        .unwrap();
    let after = snapshot(&draft);
    assert_eq!((after.1, after.2), (REV + 2, 2));
    assert_eq!(
        action_wire(&draft)["inputs"]["duration"]["value"]["value"],
        86_400_000
    );
    let reopened = reopened(&after.0);
    assert_eq!(reopened.editor().undo_depth(), 0);
    assert_eq!(reopened.to_bytes().unwrap(), after.0);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        action_wire(&draft)["inputs"]["duration"]["value"]["value"],
        0
    );
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    assert!(draft.editor().document().body().is_empty());
}

#[test]
fn wait_milliseconds_rejects_unset_wrong_modes_role_key_version_and_stale_without_mutation() {
    for input in [
        Input::Duration(DurationLiteral::from_wire("1").unwrap()),
        Input::Text("1".into()),
        Input::Boolean(false),
        Input::Variable(id("another")),
    ] {
        assert_eq!(wait(input), Err(EditError::InvalidBinding));
    }
    assert_eq!(
        Action::catalog(
            SYSTEM_WAIT_ID,
            1,
            Bindings {
                inputs: [("duration".into(), millis(1))].into(),
                ..Bindings::default()
            },
        ),
        Err(EditError::InvalidBinding),
    );
    let mut draft = draft();
    draft
        .dispatch(insert(None, REV, "wait_a", wait(millis(1)).unwrap()))
        .unwrap();
    let prior = snapshot(&draft);
    for command in [
        update(REV, V2, change(Some(millis(0)))),
        update(REV + 1, 1, change(Some(millis(0)))),
        update(REV + 1, V2, change(None)),
        update(
            REV + 1,
            V2,
            change(Some(Input::Duration(
                DurationLiteral::from_wire("0").unwrap(),
            ))),
        ),
        update(
            REV + 1,
            V2,
            Change::Input {
                key: "timeout_ms_seed".into(),
                value: Some(millis(0)),
            },
        ),
        update(
            REV + 1,
            V2,
            Change::Output {
                key: "duration".into(),
                value: Some(id("another")),
            },
        ),
    ] {
        assert!(draft.dispatch(command).is_err());
        assert_eq!(snapshot(&draft), prior);
    }
}

#[test]
fn only_the_v2_literal_can_reopen_no_numeric_lexeme_fallback() {
    let mut draft = draft();
    draft
        .dispatch(insert(None, REV, "wait_a", wait(millis(0)).unwrap()))
        .unwrap();
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let seed = serde_json::to_string(&wire).unwrap();
    assert!(seed.contains(r#""type":"Duration","value":0"#));
    assert!(seed.contains(r#""version":2"#));
    for raw in ["0", "1", "86400000"] {
        let wire = seed.replace(
            r#""type":"Duration","value":0"#,
            &format!(r#""type":"Duration","value":{raw}"#),
        );
        assert!(matches!(
            decode(wire.as_bytes()).unwrap(),
            OpenedWorkflow::Editable(_)
        ));
    }
    for raw in [
        "-1",
        "-0",
        "1.0",
        "1e0",
        "null",
        "false",
        "\"1\"",
        "86400001",
        "18446744073709551616",
    ] {
        let wire = seed.replace(
            r#""type":"Duration","value":0"#,
            &format!(r#""type":"Duration","value":{raw}"#),
        );
        match decode(wire.as_bytes()) {
            Ok(OpenedWorkflow::ReadOnly(original)) => {
                assert_eq!(original.original_bytes(), wire.as_bytes())
            }
            Err(lensweft_editor::workflow::WorkflowError::Invalid(
                "inexact Wait milliseconds number spelling",
            )) if matches!(raw, "-0" | "1e0") => (),
            _ => panic!("invalid duration unexpectedly decoded: {raw}"),
        }
    }
    let stock_v1: serde_json::Value =
        serde_json::from_str(&seed.replace(r#""version":2"#, r#""version":1"#)).unwrap();
    let expected_v1 = serde_json::to_string_pretty(&stock_v1).unwrap();
    let expected_number = r#""value": 0"#;
    assert_eq!(expected_v1.matches(expected_number).count(), 1);
    for raw in ["0", "1", "86400000", "86400001", "18446744073709551616"] {
        let wire = seed.replace(r#""version":2"#, r#""version":1"#).replace(
            r#""type":"Duration","value":0"#,
            &format!(r#""type":"Duration","value":{raw}"#),
        );
        // The incumbent Editor already round-trips the exact unitless v1
        // value, including values beyond the v2 cap or a machine integer.
        let legacy = reopened(wire.as_bytes());
        let mut expected = expected_v1.replace(expected_number, &format!(r#""value": {raw}"#));
        expected.push('\n');
        assert_eq!(legacy.to_bytes().unwrap(), expected.as_bytes());
        let [Node::Action {
            action: Action::Catalog(node),
            ..
        }] = legacy.editor().document().body()
        else {
            panic!("historical Wait must remain a catalog action");
        };
        let Input::Duration(actual) = &node.bindings().inputs["duration"] else {
            panic!("historical Wait must remain an opaque Duration");
        };
        assert_eq!(actual.as_wire(), raw);
        assert_eq!(actual.milliseconds(), None);
    }
    for wire in [
        seed.replace(r#""version":2"#, r#""version":3"#),
        seed.replace(r#""action":"system.wait""#, r#""action":"desktop.wait""#),
        seed.replace(r#""duration":"#, r#""timeout_ms_seed":"#),
        seed.replace(
            r#""duration":{"kind":"literal","value":{"type":"Duration","value":0}}"#,
            r#""duration":{"kind":"variable","id":"wrong"}"#,
        ),
    ] {
        let OpenedWorkflow::ReadOnly(original) = decode(wire.as_bytes()).unwrap() else {
            panic!("wrong action/version/field/mode inherited Wait v2");
        };
        assert_eq!(original.original_bytes(), wire.as_bytes());
    }
}

#[test]
fn wait_v2_uses_real_workflow_encoder_before_candidate_commit() {
    let mut draft = draft();
    draft
        .dispatch(insert(None, REV, "wait_a", wait(millis(0)).unwrap()))
        .unwrap();
    // Reopen a legal nearly-full document with one v2 node and ordinary Text.
    let mut wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let Value::Array(body) = &mut wire["body"] else {
        unreachable!()
    };
    body.push(json!({
        "id":"pad","kind":"action","action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":""}}},"outputs":{}
    }));
    let empty = serde_json::to_vec(&wire).unwrap();
    wire["body"][1]["inputs"]["message"]["value"]["value"] =
        json!("p".repeat(MAX_WORKFLOW_BYTES - empty.len()));
    let bytes = serde_json::to_vec(&wire).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut draft = reopened(&bytes);
    let before = snapshot(&draft);
    assert_eq!(before.0.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(
        draft.dispatch_with_diagnostic(update(REV + 1, V2, change(Some(millis(86_400_000))))),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(
            Some(id("pad")),
            REV + 1,
            "wait_b",
            wait(millis(0)).unwrap()
        )),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(snapshot(&draft), before);
    assert!(
        matches!(draft.editor().document().body().first(), Some(Node::Action { action, .. }) if action.version() == V2)
    );
}
