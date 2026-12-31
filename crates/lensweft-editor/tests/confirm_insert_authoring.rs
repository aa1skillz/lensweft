//! Synthetic, in-memory Confirm v2 Insert only. Never prompts or saves a file.
use lensweft_catalog::{
    availability, Availability, SYSTEM_CONFIRM_AUTHORING_VERSION as V2,
    SYSTEM_CONFIRM_ID as CONFIRM, SYSTEM_WAIT_ID,
};
use lensweft_editor::{
    workflow::{
        decode, ConfirmTimeoutMillis, DraftEditError, DurationLiteral, OpenedWorkflow,
        ReadOnlyReason, WaitDurationMillis, WorkflowDraft, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

const REV: u64 = 7;

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn variable(id_str: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(id_str),
        name: "Same label".into(),
        ty,
        scope,
    }
}

fn blank() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert Confirm",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_confirm"),
                REV,
                vec![],
                vec![
                    variable("text_in", Scalar::Text, Scope::Input),
                    variable("text_local", Scalar::Text, Scope::Local),
                    variable("bool_in", Scalar::Boolean, Scope::Input),
                    variable("bool_out", Scalar::Boolean, Scope::Output),
                    variable("bool_local", Scalar::Boolean, Scope::Local),
                ],
            )
            .unwrap(),
        ),
    )
}

fn timeout(ms: u32) -> Input {
    Input::Duration(DurationLiteral::from_confirm_timeout(
        ConfirmTimeoutMillis::new(ms).unwrap(),
    ))
}

fn binding(message: Input, timeout: Input, destination: &str) -> Bindings {
    Bindings {
        inputs: [("message".into(), message), ("timeout".into(), timeout)].into(),
        outputs: [("approved".into(), id(destination))].into(),
    }
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_confirm"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("confirmed"),
        action,
    }
}

fn as_value(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn reproject(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("expected exact editable bytes");
    };
    draft
}

fn inert_action() -> Action {
    Action::catalog(
        CONFIRM,
        V2,
        binding(Input::Text("Keep exact".into()), timeout(1), "bool_out"),
    )
    .unwrap()
}

fn unchanged(draft: &mut WorkflowDraft, command: Command) {
    let bytes = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let rev = draft.editor().document().revision();
    let undo = draft.editor().undo_depth();
    assert!(draft.dispatch_with_diagnostic(command).is_err());
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().document().revision(), rev);
    assert_eq!(draft.editor().undo_depth(), undo);
}

#[test]
fn confirm_insert_preserves_opaque_message_typed_timeout_writable_id_and_one_undo() {
    let message = "  Một e\u{301} \r\n  ";
    for (input, expected, ms, destination) in [
        (
            Input::Text(message.into()),
            json!({"kind":"literal","value":{"type":"Text","value":message}}),
            1,
            "bool_out",
        ),
        (
            Input::Variable(id("text_in")),
            json!({"kind":"variable","id":"text_in"}),
            86_400_000,
            "bool_local",
        ),
    ] {
        let mut draft = blank();
        let vars = as_value(&draft)["variables"].clone();
        let action =
            Action::catalog(CONFIRM, V2, binding(input, timeout(ms), destination)).unwrap();
        draft.dispatch(insert(action, REV)).unwrap();
        let wire = as_value(&draft);
        assert_eq!(wire["schema_version"], 1);
        assert_eq!(wire["variables"], vars);
        assert_eq!(
            wire["body"],
            json!([{
                "kind":"action","id":"confirmed","action":"system.confirm","version":2,
                "inputs":{"message":expected,"timeout":{"kind":"literal","value":{"type":"Duration","value":ms}}},
                "outputs":{"approved":destination},
            }])
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(reproject(&bytes).to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(as_value(&draft)["variables"], vars);
        assert!(draft.editor().document().body().is_empty());
    }
    assert_eq!(availability(CONFIRM, Some(V2)), Availability::Unsupported);
}

#[test]
fn confirm_insert_rejects_wrong_modes_and_scope() {
    assert!(ConfirmTimeoutMillis::new(0).is_none());
    assert!(ConfirmTimeoutMillis::new(86_400_001).is_none());
    for (message, time, output) in [
        (Input::Text(" ".into()), timeout(1), "bool_out"),
        (Input::Text("é".repeat(4096) + "a"), timeout(1), "bool_out"),
        (
            Input::Text("real message".into()),
            Input::Variable(id("text_in")),
            "bool_out",
        ),
        (
            Input::Text("real message".into()),
            Input::Duration(DurationLiteral::from_wire("1").unwrap()),
            "bool_out",
        ),
        (
            Input::Text("real message".into()),
            Input::Duration(DurationLiteral::from_millis(
                WaitDurationMillis::new(1).unwrap(),
            )),
            "bool_out",
        ),
        (Input::Text("real message".into()), timeout(1), "bool_in"),
        (Input::Text("real message".into()), timeout(1), "text_local"),
        (Input::Text("real message".into()), timeout(1), "retired"),
        (Input::Variable(id("text_local")), timeout(1), "bool_out"),
        (Input::Variable(id("bool_in")), timeout(1), "bool_out"),
    ] {
        if let Ok(action) = Action::catalog(CONFIRM, V2, binding(message, time, output)) {
            unchanged(&mut blank(), insert(action, REV));
        }
    }
    let mut wrong = binding(Input::Text("shape".into()), timeout(1), "bool_out");
    wrong.outputs.insert("cancelled".into(), id("bool_local"));
    assert_eq!(
        Action::catalog(CONFIRM, V2, wrong),
        Err(EditError::InvalidBinding)
    );

    let admitted = inert_action();
    let mut draft = blank();
    unchanged(&mut draft, insert(admitted.clone(), REV - 1));
}

#[test]
fn a_confirm_can_make_its_variable_and_be_changed_in_one_edit_each() {
    let mut draft = blank();
    let before = as_value(&draft);
    let new = binding(Input::Text("new".into()), timeout(1), "new_local");
    draft
        .dispatch(Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("confirmed"),
            action: Action::catalog(CONFIRM, V2, new).unwrap(),
            variables: vec![Variable {
                name: "Approved".into(),
                ..variable("new_local", Scalar::Boolean, Scope::Local)
            }],
        })
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(as_value(&draft)["variables"], before["variables"]);
    assert_eq!(as_value(&draft)["body"], before["body"]);

    let mut draft = blank();
    draft.dispatch(insert(inert_action(), REV)).unwrap();
    let revision = draft.editor().document().revision();
    let change = |key: &str, value| Command::SetBinding {
        workflow: id("inert_confirm"),
        revision,
        node_id: id("confirmed"),
        binding: Binding::Field {
            action: CONFIRM.into(),
            version: V2,
            change: Change::Input {
                key: key.into(),
                value,
            },
        },
    };
    for refused in [
        change("message", Some(Input::Text(" ".into()))),
        change("message", None),
        change("message", Some(Input::Variable(id("text_local")))),
        change("timeout", None),
        change(
            "timeout",
            Some(Input::Duration(DurationLiteral::from_wire("5").unwrap())),
        ),
    ] {
        unchanged(&mut draft, refused);
    }
    draft
        .dispatch(change("timeout", Some(timeout(5_000))))
        .unwrap();
    let step = as_value(&draft)["body"][0].clone();
    assert_eq!(step["inputs"]["timeout"]["value"]["value"], 5_000);
    assert_eq!(draft.editor().undo_depth(), 2);
    let bytes = draft.to_bytes().unwrap();
    assert_eq!(reproject(&bytes).to_bytes().unwrap(), bytes);
}

#[test]
fn confirm_raw_version_and_millis_refuse_noncanonical_and_preserve_legacy_readonly() {
    let mut draft = blank();
    draft.dispatch(insert(inert_action(), REV)).unwrap();
    let compact = serde_json::to_string(&as_value(&draft)).unwrap();
    let invalid = |raw: String| match decode(raw.as_bytes()) {
        Ok(OpenedWorkflow::ReadOnly(old)) => assert_eq!(old.original_bytes(), raw.as_bytes()),
        Err(_) => (),
        Ok(OpenedWorkflow::Editable(_)) => panic!("unadmitted Confirm wire decoded: {raw}"),
    };
    for raw in [
        "0", "-0", "-1", "\"1\"", "1e0", "1.0", "+1", "01", "false", "null", "86400001",
    ] {
        let wire = compact.replace(
            r#""type":"Duration","value":1"#,
            &format!(r#""type":"Duration","value":{raw}"#),
        );
        assert_ne!(wire, compact);
        invalid(wire);
    }
    for raw in ["\"2\"", "2.0", "2e0", "3"] {
        let wire = compact.replace(r#""version":2"#, &format!(r#""version":{raw}"#));
        assert_ne!(wire, compact);
        invalid(wire);
    }
    invalid(compact.replace(r#""type":"Duration""#, r#""type":"Integer""#));
    invalid(compact.replace(
        r#""type":"Duration","value":1"#,
        r#""type":"Duration","value":1,"value":1"#,
    ));
    for unitless in ["0", "1", "18446744073709551616"] {
        let legacy = compact.replace(r#""version":2"#, r#""version":1"#).replace(
            r#""type":"Duration","value":1"#,
            &format!(r#""type":"Duration","value":{unitless}"#),
        );
        let OpenedWorkflow::ReadOnly(old) = decode(legacy.as_bytes()).unwrap() else {
            panic!("legacy Confirm must stay readonly");
        };
        assert_eq!(old.reason(), &ReadOnlyReason::UnsupportedV1("literal type"));
        assert_eq!(old.original_bytes(), legacy.as_bytes());
    }
}

#[test]
fn confirm_and_wait_payloads_are_distinct_and_confirm_uses_real_insert_encoder_cap() {
    let wait = |duration| {
        Action::catalog(
            SYSTEM_WAIT_ID,
            V2,
            Bindings {
                inputs: [("duration".into(), duration)].into(),
                outputs: Default::default(),
            },
        )
    };
    assert!(wait(Input::Duration(DurationLiteral::from_millis(
        WaitDurationMillis::new(0).unwrap()
    )))
    .is_ok());
    assert_eq!(wait(timeout(1)), Err(EditError::InvalidBinding));
    assert_eq!(
        Action::catalog(
            SYSTEM_WAIT_ID,
            1,
            Bindings {
                inputs: [("duration".into(), timeout(1))].into(),
                outputs: Default::default(),
            }
        ),
        Err(EditError::InvalidBinding)
    );

    let mut inserted = blank();
    inserted.dispatch(insert(inert_action(), REV)).unwrap();
    let compact = serde_json::to_vec(&as_value(&inserted)).unwrap();
    let pad = MAX_WORKFLOW_BYTES - compact.len();
    let padded = |padding| {
        let mut wire = as_value(&blank());
        wire["name"] = json!(wire["name"].as_str().unwrap().to_owned() + &"X".repeat(padding));
        reproject(&serde_json::to_vec(&wire).unwrap())
    };
    let mut exact = padded(pad);
    exact.dispatch(insert(inert_action(), REV)).unwrap();
    let bytes = exact.to_bytes().unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(reproject(&bytes).to_bytes().unwrap(), bytes);
    assert_eq!(exact.editor().undo_depth(), 1);

    let mut overflow = padded(pad + 1);
    let before = overflow.to_bytes().unwrap();
    let history = overflow.editor().history_state();
    assert_eq!(
        overflow.dispatch_with_diagnostic(insert(inert_action(), REV)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(overflow.to_bytes().unwrap(), before);
    assert_eq!(overflow.editor().document().revision(), REV);
    assert_eq!(overflow.editor().history_state(), history);
    assert_eq!(overflow.editor().undo_depth(), 0);
}
