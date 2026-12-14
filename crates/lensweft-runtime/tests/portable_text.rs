use lensweft_catalog::{availability, Availability};
use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Id, Input};
use lensweft_runtime::{
    portable_text::{execute, Error, Request, MAX_TEXT_BYTES},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const TRIM: &[u8] = include_bytes!("../examples/text/trim.lwflow");
const REPLACE: &[u8] = include_bytes!("../examples/text/replace.lwflow");

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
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

fn run(wire: &[u8], inputs: &HashMap<Id, Input>) -> Result<Bound<String>, Error> {
    let mut slot = None;
    let result = execute(
        request(wire, inputs, &StopSignal::default().control()),
        &mut slot,
    );
    assert_eq!(slot.is_some(), result.is_ok());
    result.map(|()| slot.unwrap())
}

fn literal(value: &str) -> Value {
    json!({"kind": "literal", "value": {"type": "Text", "value": value}})
}

fn replace(text: &str, from: &str, to: &str) -> Result<String, Error> {
    let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
    let fields = &mut doc["body"][0]["inputs"];
    fields["text"] = literal(text);
    fields["from"] = literal(from);
    fields["to"] = literal(to);
    run(&serde_json::to_vec(&doc).unwrap(), &HashMap::new()).map(|step| step.value)
}

#[test]
fn two_exact_workflows_transfer_clean_text_by_id_without_enabling_the_catalog() {
    let step = run(TRIM, &HashMap::new()).unwrap();
    assert_eq!(step.node_id, id("cleanCode"));
    assert_eq!(step.destination, id("trimmed"));
    assert_eq!(step.value, "Đơn/2026/08");
    let code = run(
        REPLACE,
        &HashMap::from([(step.destination, Input::Text(step.value))]),
    )
    .unwrap();
    assert_eq!(code.node_id, id("normalizeCode"));
    assert_eq!(code.destination, id("code"));
    assert_eq!(code.value, "Đơn-2026-08");
    for action in ["text.trim", "text.replace"] {
        assert_eq!(availability(action, Some(1)), Availability::Unsupported);
    }
}

#[test]
fn trim_removes_only_edge_whitespace_and_can_bind_a_local() {
    let mut doc: Value = serde_json::from_slice(TRIM).unwrap();
    doc["variables"][0]["scope"] = json!("local");
    for (value, expected) in [
        (" \n\t\u{a0}\u{3000}", ""),
        ("\t a\n  b\r\n", "a\n  b"),
        ("\u{feff}a\u{200b} ", "\u{feff}a\u{200b}"),
    ] {
        doc["body"][0]["inputs"]["text"] = literal(value);
        let result = run(&serde_json::to_vec(&doc).unwrap(), &HashMap::new()).unwrap();
        assert_eq!(result.value, expected);
    }
}

#[test]
fn replacement_is_literal_case_sensitive_non_overlapping_and_never_recursive() {
    for (text, from, to, expected) in [
        ("aaaaa", "aa", "x", "xxa"),
        ("$1.😊.😊", ".😊", "$1", "$1$1$1"),
        ("A/a/a", "a", "aaa", "A/aaa/aaa"),
        ("é e\u{301}", "é", "", " e\u{301}"),
        ("", "x", "y", ""),
        ("A\0B\n", "\0", "", "AB\n"),
    ] {
        assert_eq!(replace(text, from, to).unwrap(), expected);
    }
    assert_eq!(replace("abc", "", "x"), Err(Error::EmptyPattern));
}

#[test]
fn caps_inputs_and_expansion_in_utf8_bytes_including_the_unmatched_suffix() {
    let limit = "💡".repeat(MAX_TEXT_BYTES / 4);
    assert_eq!(replace(&limit, "x", "y").unwrap(), limit);
    assert_eq!(replace("x", "x", &limit).unwrap(), limit);
    assert_eq!(replace("xy", "x", &limit), Err(Error::TooLarge));
    assert_eq!(replace("xx", "x", &limit), Err(Error::TooLarge));
    let oversized = format!("{limit}!");
    for (text, from, to) in [
        (&*oversized, "!", ""),
        ("", &*oversized, ""),
        ("", "a", &*oversized),
    ] {
        assert_eq!(replace(text, from, to), Err(Error::TooLarge));
    }
    let inputs = HashMap::from([(id("trimmed"), Input::Text(oversized))]);
    assert!(matches!(run(REPLACE, &inputs), Err(Error::TooLarge)));
    assert!(matches!(
        run(&vec![b' '; MAX_WORKFLOW_BYTES + 1], &HashMap::new()),
        Err(Error::TooLarge)
    ));
}

#[test]
fn only_the_exact_text_variable_bindings_are_admitted_including_reused_ids() {
    let input = (id("trimmed"), Input::Text("a/b".into()));
    let wrong = (id("other"), Input::Text("x".into()));
    for args in [
        HashMap::new(),
        HashMap::from([wrong.clone()]),
        HashMap::from([input.clone(), wrong]),
        HashMap::from([(id("trimmed"), Input::FilePath("a/b".into()))]),
        HashMap::from([(id("trimmed"), Input::Variable(id("trimmed")))]),
    ] {
        assert!(matches!(run(REPLACE, &args), Err(Error::InvalidBinding)));
    }
    let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
    doc["variables"].as_array_mut().unwrap().push(json!({
        "id":"resultText", "name":"Result", "type":"Text", "scope":"input"
    }));
    let fields = &mut doc["body"][0]["inputs"];
    fields["from"] = json!({"kind":"variable","id":"trimmed"});
    fields["to"] = json!({"kind":"variable","id":"resultText"});
    let args = HashMap::from([input, (id("resultText"), Input::Text("ok".into()))]);
    let result = run(&serde_json::to_vec(&doc).unwrap(), &args).unwrap();
    assert_eq!(result.value, "ok");
}

#[test]
fn fail_closed_on_scope_policy_version_non_text_action_or_extra_steps() {
    let original: Value = serde_json::from_slice(TRIM).unwrap();
    for (path, value) in [
        ("/variables/0/scope", json!("input")),
        ("/variables/0/type", json!("Boolean")),
        ("/body/0/outputs/text", json!("other")),
        ("/body/0/version", json!(2)),
        (
            "/body/0/inputs/text",
            json!({"kind":"variable","id":"trimmed"}),
        ),
        ("/body/0/inputs/text/value/type", json!("FilePath")),
        (
            "/body/0/inputs/text",
            json!({"kind":"expression","value":"none"}),
        ),
    ] {
        let mut doc = original.clone();
        *doc.pointer_mut(path).unwrap() = value;
        assert!(run(&serde_json::to_vec(&doc).unwrap(), &HashMap::new()).is_err());
    }
    for (key, value) in [("disabled", json!(true)), ("policy", json!({}))] {
        let mut doc = original.clone();
        doc["body"][0][key] = value;
        assert!(run(&serde_json::to_vec(&doc).unwrap(), &HashMap::new()).is_err());
    }
    let mut doc = original.clone();
    let mut other = doc["body"][0].clone();
    other["id"] = json!("other");
    other["action"] = json!("text.sanitize_filename");
    other["outputs"] = json!({"name":"trimmed"});
    for body in [
        json!([other]),
        json!([original["body"][0], other]),
        json!([]),
    ] {
        doc["body"] = body;
        assert!(matches!(
            run(&serde_json::to_vec(&doc).unwrap(), &HashMap::new()),
            Err(Error::Unsupported)
        ));
    }
}

#[test]
fn unchanged_revision_number_does_not_substitute_for_exact_bytes_or_allow_rebinding() {
    let control = StopSignal::default().control();
    let inputs = HashMap::new();
    let mut slot = None;
    let mut changed = TRIM.to_vec();
    changed.push(b' ');
    let stale = Request {
        workflow: &changed,
        ..request(TRIM, &inputs, &control)
    };
    assert_eq!(execute(stale, &mut slot), Err(Error::StaleRevision));
    assert!(slot.is_none());
    execute(request(TRIM, &inputs, &control), &mut slot).unwrap();
    assert_eq!(
        execute(request(REPLACE, &inputs, &control), &mut slot),
        Err(Error::Occupied)
    );
    assert_eq!(slot.unwrap().value, "Đơn/2026/08");
}

#[test]
fn stop_cancel_and_expired_original_deadline_never_bind() {
    let stop = StopSignal::default();
    let control = stop.control();
    let inputs = HashMap::new();
    let deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    let mut slot = None;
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
        let req = Request {
            deadline,
            ..request(TRIM, &inputs, &control)
        };
        assert_eq!(execute(req, &mut slot), Err(Error::Wait(error)));
        assert!(slot.is_none());
    }
}
