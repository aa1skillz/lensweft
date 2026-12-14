use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Binding, Change, Command, Id, Input,
};
use lensweft_runtime::portable_text::{
    check_bindings, execute, BindingIssue, CheckError, Error, Request, MAX_TEXT_BYTES,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const TRIM: &[u8] = include_bytes!("../examples/text/trim.lwflow");
const REPLACE: &[u8] = include_bytes!("../examples/text/replace.lwflow");
const NAME: &[u8] = include_bytes!("../examples/text/sanitize_filename.lwflow");

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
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

fn literal(value: &str) -> Value {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn all_variables() -> Vec<u8> {
    let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
    for (key, source) in [("from", "privateNeedle"), ("to", "privateTarget")] {
        doc["variables"].as_array_mut().unwrap().push(json!({
            "id":source,"name":source,"type":"Text","scope":"input"
        }));
        doc["body"][0]["inputs"][key] = json!({"kind":"variable","id":source});
    }
    serde_json::to_vec(&doc).unwrap()
}

#[test]
fn collect_every_bad_input_without_echoing_any_host_data() {
    use BindingIssue::*;
    let control = StopSignal::default().control();
    let wire = all_variables();
    let host = HashMap::from([
        (id("privateNeedle"), Input::Text(String::new())),
        (id("privateTarget"), Input::FilePath("private path".into())),
        (id("privateExtra"), Input::Text("private value".into())),
    ]);
    // Three supplied for three required IDs, but one does not belong.
    let rejection = check_bindings(request(&wire, &host, &control)).unwrap_err();
    assert_eq!(
        rejection.issues,
        [
            Missing("text"),
            EmptyPattern,
            NotText("to"),
            UnexpectedInput
        ]
    );
    assert_eq!(rejection.reason, Error::InvalidBinding);
    assert!(!format!("{rejection:?}").contains("private"));
    let mut slot = None;
    assert_eq!(
        execute(request(&wire, &host, &control), &mut slot),
        Err(rejection.reason)
    );
    assert!(slot.is_none());
}

#[test]
fn report_each_use_of_a_shared_variable_once_per_field() {
    use BindingIssue::*;
    let control = StopSignal::default().control();
    let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
    doc["body"][0]["inputs"]["from"] = json!({"kind":"variable","id":"trimmed"});
    let wire = serde_json::to_vec(&doc).unwrap();
    for (input, expected) in [
        (None, [Missing("text"), Missing("from")]),
        (
            Some(Input::Variable(id("private"))),
            [NotText("text"), NotText("from")],
        ),
        (
            Some(Input::Text("📘".repeat(MAX_TEXT_BYTES / 4 + 1))),
            [TooLarge("text"), TooLarge("from")],
        ),
    ] {
        let host = input.into_iter().map(|v| (id("trimmed"), v)).collect();
        let rejection = check_bindings(request(&wire, &host, &control)).unwrap_err();
        assert_eq!(rejection.issues, expected);
    }
    let mut host = HashMap::from([(id("trimmed"), Input::Text("x".into()))]);
    check_bindings(request(&wire, &host, &control)).unwrap();
    let mut slot = None;
    host.insert(id("extra"), Input::Boolean(false));
    assert_eq!(
        execute(request(&wire, &host, &control), &mut slot),
        Err(Error::InvalidBinding)
    );
    assert!(slot.is_none());
}

#[test]
fn missing_and_renamed_keys_are_not_empty_replacements_or_bindable_drafts() {
    let control = StopSignal::default().control();
    let host = HashMap::new();
    let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
    doc["body"][0]["inputs"] =
        json!({"text":literal("a b"), "from":literal(" "), "to":literal("")});
    let wire = serde_json::to_vec(&doc).unwrap();
    check_bindings(request(&wire, &host, &control)).unwrap();
    let mut slot = None;
    execute(request(&wire, &host, &control), &mut slot).unwrap();
    assert_eq!(slot.unwrap().value, "ab");
    let mut missing = doc.clone();
    missing["body"][0]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("to");
    let mut renamed = doc.clone();
    let fields = renamed["body"][0]["inputs"].as_object_mut().unwrap();
    let value = fields.remove("from").unwrap();
    fields.insert("needle".into(), value);
    doc["body"][0]["version"] = json!(2);
    for invalid in [missing, renamed, doc] {
        let bytes = serde_json::to_vec(&invalid).unwrap();
        assert_eq!(
            check_bindings(request(&bytes, &host, &control)),
            Err(CheckError::from(Error::InvalidBinding))
        );
    }
}

#[test]
fn one_binding_edit_and_undo_require_a_new_pin_each_time() {
    let control = StopSignal::default().control();
    let host = HashMap::new();
    let OpenedWorkflow::Editable(mut draft) = decode(REPLACE).unwrap() else {
        panic!()
    };
    draft
        .dispatch(Command::SetBinding {
            workflow: id("normalize"),
            revision: 1,
            node_id: id("normalizeCode"),
            binding: Binding::Field {
                action: "text.replace".into(),
                version: 1,
                change: Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text("first/last".into())),
                },
            },
        })
        .unwrap();
    let edited = draft.to_bytes().unwrap();
    check_bindings(request(&edited, &host, &control)).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    let restored = draft.to_bytes().unwrap();
    let stale = Request {
        workflow: &restored,
        ..request(&edited, &host, &control)
    };
    assert_eq!(
        check_bindings(stale),
        Err(CheckError::from(Error::StaleRevision))
    );
    assert_eq!(
        check_bindings(request(&restored, &host, &control))
            .unwrap_err()
            .issues,
        [BindingIssue::Missing("text")]
    );
}

#[test]
fn input_check_does_not_run_or_promise_the_result() {
    let control = StopSignal::default().control();
    let host = HashMap::new();
    for fixture in [TRIM, NAME] {
        check_bindings(request(fixture, &host, &control)).unwrap();
    }
    let mut replace: Value = serde_json::from_slice(REPLACE).unwrap();
    replace["body"][0]["inputs"] = json!({"text":literal("aa"), "from":literal("a"), "to":literal(&"x".repeat(MAX_TEXT_BYTES))});
    let mut name: Value = serde_json::from_slice(NAME).unwrap();
    name["body"][0]["inputs"]["text"] = literal("...");
    for (doc, failure) in [(replace, Error::TooLarge), (name, Error::EmptyFilename)] {
        let bytes = serde_json::to_vec(&doc).unwrap();
        check_bindings(request(&bytes, &host, &control)).unwrap();
        let mut slot = None;
        assert_eq!(
            execute(request(&bytes, &host, &control), &mut slot),
            Err(failure)
        );
        assert!(slot.is_none());
    }
}

#[test]
fn budget_and_stop_take_precedence_over_any_input_diagnostic() {
    let signal = StopSignal::default();
    let control = signal.control();
    let deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    for expected in [
        WaitError::TimedOut,
        WaitError::Cancelled,
        WaitError::Stopped,
    ] {
        match expected {
            WaitError::Cancelled => control.cancel(),
            WaitError::Stopped => signal.stop(),
            _ => {}
        }
        let host = HashMap::new();
        let req = Request {
            deadline,
            ..request(REPLACE, &host, &control)
        };
        assert_eq!(
            check_bindings(req),
            Err(CheckError::from(Error::Wait(expected)))
        );
    }
}
