//! One pure data.parse_json@1 step. Independently pin the actual saved draft;
//! neither the JSON text nor strings inside it are workflow instructions.
use lensweft_editor::{
    workflow::{decode, open, JsonValue, OpenedWorkflow, WorkflowDraft, MAX_JSON_DEPTH},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::{
    portable_text::{
        check_bindings, check_json, execute, execute_json, BindingIssue, CheckError, Error,
        Request, MAX_TEXT_BYTES,
    },
    simulation::Plan,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const WIRE: &[u8] = include_bytes!("../examples/parse_json.lwflow");
const TRIM: &[u8] = include_bytes!("../examples/text/trim.lwflow");

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn host(text: &str) -> HashMap<Id, Input> {
    HashMap::from([(id("source"), Input::Text(text.into()))])
}

fn request<'a>(
    workflow: &'a [u8],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
) -> Request<'a> {
    Request {
        workflow,
        inputs,
        control,
        revision_hash: Sha256::digest(workflow).into(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    }
}

fn refused(wire: &[u8], inputs: &HashMap<Id, Input>, reason: Error) -> CheckError {
    let control = StopSignal::default().control();
    let err = check_json(request(wire, inputs, &control)).unwrap_err();
    assert_eq!(err.reason, reason);
    assert!(!format!("{err:?}").contains("private"));
    let mut slot = None;
    assert_eq!(
        execute_json(request(wire, inputs, &control), &mut slot),
        Err(reason)
    );
    assert!(slot.is_none());
    err
}

#[test]
fn author_literal_undo_save_reopen_and_bind_a_typed_local() {
    let document = WorkflowDocument::new(id("flow"), 1, vec![]).unwrap();
    let mut draft = WorkflowDraft::new("Invoice", EditorSession::new(document));
    draft
        .dispatch(Command::AddVariable {
            workflow: id("flow"),
            revision: 1,
            variable: Variable {
                id: id("result"),
                name: "Result".into(),
                ty: Scalar::Json,
                scope: Scope::Local,
            },
        })
        .unwrap();
    let action = Action::catalog("data.parse_json", 1, Bindings {
        inputs: [("text".into(), Input::Text(r#"{"code":"0007","amount":9007199254740993.0100,"tags":["Đơn",""],"paid":false,"memo":null}"#.into()))].into(),
        outputs: [("value".into(), id("result"))].into(),
    }).unwrap();
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("flow"),
                revision: 2,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("parse"),
            action,
        })
        .unwrap();
    let original = draft.editor().document().clone();
    let edit = |value| Command::SetBinding {
        workflow: id("flow"),
        revision: 3,
        node_id: id("parse"),
        binding: Binding::Field {
            action: "data.parse_json".into(),
            version: 1,
            change: Change::Input {
                key: "text".into(),
                value: Some(value),
            },
        },
    };
    assert_eq!(
        draft.dispatch(edit(Input::Variable(id("result")))),
        Err(EditError::InvalidScope)
    );
    assert_eq!(&original, draft.editor().document());
    draft.dispatch(edit(Input::Text("bad".into()))).unwrap();
    refused(
        &draft.to_bytes().unwrap(),
        &HashMap::new(),
        Error::InvalidJson,
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), original.body());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("read-only")
    };
    assert_eq!(draft.editor().document(), reopened.editor().document());
    assert!(Plan::validate(reopened.editor().document(), &[]).is_err());
    let bytes = std::fs::read(&path).unwrap();
    let inputs = HashMap::new();
    let control = StopSignal::default().control();
    let mut slot = None;
    let req = || request(&bytes, &inputs, &control);
    check_json(req()).unwrap();
    execute_json(req(), &mut slot).unwrap();
    assert_eq!(execute_json(req(), &mut slot), Err(Error::Occupied));
    let step = slot.unwrap();
    assert_eq!(
        (step.node_id, step.destination),
        (id("parse"), id("result"))
    );
    let value = step.value.as_value();
    assert_eq!(value["code"], "0007");
    assert_eq!(
        value["amount"].as_number().unwrap().to_string(),
        "9007199254740993.0100"
    );
    assert_eq!(value["tags"], json!(["Đơn", ""]));
    assert_eq!(value["paid"], false);
    assert_eq!(value.get("memo"), Some(&Value::Null));
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn variables_preserve_json_values_including_null_not_an_empty_slot() {
    let control = StopSignal::default().control();
    for (text, expected) in [
        ("null", Value::Null),
        (" true ", json!(true)),
        ("-12", json!(-12)),
        (r#""""#, json!("")),
        (r#"[null,false,{}]"#, json!([null, false, {}])),
        (
            r#"{"$serde_json::private::Number":"007"}"#,
            json!({"$serde_json::private::Number":"007"}),
        ),
    ] {
        let inputs = host(text);
        let mut slot = None;
        check_json(request(WIRE, &inputs, &control)).unwrap();
        execute_json(request(WIRE, &inputs, &control), &mut slot).unwrap();
        let step = slot.unwrap();
        assert_eq!(step.node_id, id("parseInvoice"));
        assert_eq!(step.destination, id("invoiceData"));
        assert_eq!(step.value.as_value(), &expected);
    }
}

#[test]
fn preflight_and_execution_reject_invalid_or_ambiguous_data_without_echo() {
    for bad in [
        "",
        " ",
        "01",
        "null false",
        "Infinity",
        "NaN",
        "[1,]",
        r#""\uD800""#,
        r#"{"private":1,"private":2}"#,
        r#"[{"private":1,"\u0070rivate":2}]"#,
        r#"{"private":2}garbage"#,
    ] {
        assert!(refused(WIRE, &host(bad), Error::InvalidJson)
            .issues
            .is_empty());
    }
}

#[test]
fn utf8_size_and_depth_budgets_are_inclusive() {
    assert_eq!(MAX_TEXT_BYTES, JsonValue::MAX_BYTES);
    let exact = format!("\"{}é\"", "📘".repeat((MAX_TEXT_BYTES - 4) / 4));
    assert_eq!(exact.len(), MAX_TEXT_BYTES);
    let nested = |n| format!("{}0{}", "[".repeat(n), "]".repeat(n));
    let control = StopSignal::default().control();
    for valid in [&exact, &nested(MAX_JSON_DEPTH)] {
        let inputs = host(valid);
        check_json(request(WIRE, &inputs, &control)).unwrap();
        let mut slot = None;
        execute_json(request(WIRE, &inputs, &control), &mut slot).unwrap();
        assert!(slot.is_some());
    }
    assert_eq!(
        refused(WIRE, &host(&format!("{exact} ")), Error::TooLarge).issues,
        [BindingIssue::TooLarge("text")]
    );
    refused(WIRE, &host(&nested(MAX_JSON_DEPTH + 1)), Error::JsonTooDeep);
}

#[test]
fn no_coercion_extra_input_or_preflight_authority() {
    let control = StopSignal::default().control();
    let mut inputs = host("{}");
    check_json(request(WIRE, &inputs, &control)).unwrap();
    inputs.insert(id("privateExtra"), Input::Text("private".into()));
    assert_eq!(
        refused(WIRE, &inputs, Error::InvalidBinding).issues,
        [BindingIssue::UnexpectedInput]
    );
    inputs.remove(&id("privateExtra"));
    inputs.insert(id("source"), Input::Boolean(true));
    assert_eq!(
        refused(WIRE, &inputs, Error::InvalidBinding).issues,
        [BindingIssue::NotText("text")]
    );
    assert_eq!(
        refused(WIRE, &HashMap::new(), Error::InvalidBinding).issues,
        [BindingIssue::Missing("text")]
    );
    let mut slot = None;
    inputs = host("private");
    assert_eq!(
        execute_json(request(WIRE, &inputs, &control), &mut slot),
        Err(Error::InvalidJson)
    );
    assert!(slot.is_none());
}

#[test]
fn only_exact_schema_destination_and_adapter_are_admitted() {
    for (pointer, replacement) in [
        ("/body/0/action", json!("data.private")),
        ("/body/0/version", json!(2)),
        ("/body/0/outputs", json!({"private":"invoiceData"})),
        (
            "/body/0/outputs",
            json!({"value":"invoiceData","private":"invoiceData"}),
        ),
        ("/body/0/outputs/value", json!("source")),
        ("/variables/1/type", json!("Text")),
        ("/variables/1/scope", json!("input")),
        ("/variables/0/type", json!("JSON")),
    ] {
        let mut doc: Value = serde_json::from_slice(WIRE).unwrap();
        *doc.pointer_mut(pointer).unwrap() = replacement;
        let bytes = serde_json::to_vec(&doc).unwrap();
        let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
            panic!("{pointer}")
        };
        assert_eq!(view.original_bytes(), bytes);
        refused(&bytes, &host("null"), Error::InvalidBinding);
    }
    refused(TRIM, &HashMap::new(), Error::Unsupported);
    let control = StopSignal::default().control();
    let mut slot = None;
    let inputs = host("null");
    assert_eq!(
        check_bindings(request(WIRE, &inputs, &control)),
        Err(Error::Unsupported.into())
    );
    assert_eq!(
        execute(request(WIRE, &inputs, &control), &mut slot),
        Err(Error::Unsupported)
    );
    assert!(slot.is_none());
}

#[test]
fn pin_stop_cancellation_and_deadline_precede_data_and_prevent_publication() {
    let stop = StopSignal::default();
    let control = stop.control();
    let inputs = host("private");
    let stale = || Request {
        revision_hash: [0; 32],
        ..request(WIRE, &inputs, &control)
    };
    let mut slot = None;
    assert_eq!(check_json(stale()), Err(Error::StaleRevision.into()));
    assert_eq!(execute_json(stale(), &mut slot), Err(Error::StaleRevision));
    let deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    for error in [
        WaitError::TimedOut,
        WaitError::Cancelled,
        WaitError::Stopped,
    ] {
        match error {
            WaitError::Cancelled => control.cancel(),
            WaitError::Stopped => stop.stop(),
            _ => {}
        }
        let req = || Request {
            deadline,
            ..request(WIRE, &inputs, &control)
        };
        assert_eq!(check_json(req()), Err(Error::Wait(error).into()));
        assert_eq!(execute_json(req(), &mut slot), Err(Error::Wait(error)));
        assert!(slot.is_none());
    }
}
