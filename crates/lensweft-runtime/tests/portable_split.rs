//! Pure List<Text> output only. No live run, implicit conversion, or file grant.
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow},
    Binding, Change, Command, EditError, Id, Input, Scalar, Scope, Variable,
};
use lensweft_runtime::{
    portable_text::{
        check_bindings, check_json, check_split, execute, execute_json, execute_split,
        BindingIssue, CheckError, Error, Request, MAX_SPLIT_PARTS, MAX_TEXT_BYTES,
    },
    simulation::Plan,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const WIRE: &[u8] = include_bytes!("../examples/split.lwflow");
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn host(text: &str, delimiter: &str) -> HashMap<Id, Input> {
    HashMap::from([
        (id("code"), Input::Text(text.into())),
        (id("separator"), Input::Text(delimiter.into())),
    ])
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

fn refused(bytes: &[u8], inputs: &HashMap<Id, Input>, reason: Error) -> CheckError {
    let control = StopSignal::default().control();
    let err = check_split(request(bytes, inputs, &control)).unwrap_err();
    assert_eq!(err.reason, reason);
    assert!(!format!("{err:?}").contains("private"));
    let mut slot = None;
    assert_eq!(
        execute_split(request(bytes, inputs, &control), &mut slot),
        Err(reason)
    );
    assert!(slot.is_none());
    err
}

fn parts(text: &str, delimiter: &str) -> Vec<String> {
    let inputs = host(text, delimiter);
    let control = StopSignal::default().control();
    let mut slot = None;
    let req = || request(WIRE, &inputs, &control);
    check_split(req()).unwrap();
    execute_split(req(), &mut slot).unwrap();
    let step = slot.unwrap();
    assert_eq!(
        (step.node_id, step.destination),
        (id("splitCode"), id("segmentsList"))
    );
    assert_eq!(step.value.join(delimiter), text);
    step.value
}

#[test]
fn unicode_exact_literal_no_pattern_or_normalization_and_keep_empty_parts() {
    assert_eq!(parts("Đơn🧵007🧵🧵", "🧵"), ["Đơn", "007", "", ""]);
    assert_eq!(
        parts(":: a ::b::::C::", "::"),
        ["", " a ", "b", "", "C", ""]
    );
    assert_eq!(parts("A.*B.*C", ".*"), ["A", "B", "C"]);
    assert_eq!(parts("aaaaa", "aa"), ["", "", "a"]);
    assert_eq!(parts("é/e\u{301}", "é"), ["", "/e\u{301}"]);
    assert_eq!(parts("", " "), [""]);
    assert_eq!(parts("  ", " "), ["", "", ""]);
    assert_eq!(parts("A\r\nB\nC", "\r\n"), ["A", "B\nC"]);
}

#[test]
fn byte_and_part_limits_are_inclusive_and_never_return_partial_data() {
    let max = "🧵".repeat(MAX_TEXT_BYTES / 4);
    assert_eq!(parts(&max, "|"), [max.as_str()]);
    assert_eq!(parts("x", &max), ["x"]);
    let too_long = format!("{max}x");
    assert_eq!(
        refused(WIRE, &host(&too_long, &too_long), Error::TooLarge).issues,
        [
            BindingIssue::TooLarge("text"),
            BindingIssue::TooLarge("delimiter")
        ]
    );
    assert_eq!(
        parts(&"/".repeat(MAX_SPLIT_PARTS - 1), "/"),
        vec![""; MAX_SPLIT_PARTS]
    );
    refused(
        WIRE,
        &host(&"/".repeat(MAX_SPLIT_PARTS), "/"),
        Error::TooManyParts,
    );
    refused(WIRE, &host("private", ""), Error::EmptyDelimiter);
}

#[test]
fn edit_local_output_undo_and_repair_saved_empty_delimiter_then_repin() {
    let mut doc: Value = serde_json::from_slice(WIRE).unwrap();
    doc["body"][0]["inputs"]["delimiter"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    let old = serde_json::to_vec(&doc).unwrap();
    let inputs = HashMap::from([(id("code"), Input::Text("Đơn/007/".into()))]);
    refused(&old, &inputs, Error::EmptyDelimiter);
    let OpenedWorkflow::Editable(mut draft) = decode(&old).unwrap() else {
        panic!("not repairable")
    };
    let edit = |revision, change| Command::SetBinding {
        workflow: id("segments"),
        revision,
        node_id: id("splitCode"),
        binding: Binding::Field {
            action: "text.split".into(),
            version: 1,
            change,
        },
    };
    let delimiter = |v: &str| Change::Input {
        key: "delimiter".into(),
        value: Some(Input::Text(v.into())),
    };
    draft.dispatch(edit(1, delimiter("/"))).unwrap();
    let repaired = draft.editor().document().clone();
    assert_eq!(
        draft.dispatch(edit(2, delimiter(""))),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.editor().document(), &repaired);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(edit(2, delimiter(" "))).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), repaired.body());
    draft
        .dispatch(Command::AddVariable {
            workflow: id("segments"),
            revision: draft.editor().document().revision(),
            variable: Variable {
                id: id("local"),
                name: "Local parts".into(),
                ty: Scalar::List,
                scope: Scope::Local,
            },
        })
        .unwrap();
    draft
        .dispatch(edit(
            draft.editor().document().revision(),
            Change::Output {
                key: "parts".into(),
                value: Some(id("local")),
            },
        ))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("split.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(saved) = open(&path).unwrap() else {
        panic!("not editable")
    };
    assert_eq!(saved.editor().document(), draft.editor().document());
    assert!(Plan::validate(saved.editor().document(), &[]).is_err());
    let bytes = std::fs::read(&path).unwrap();
    let control = StopSignal::default().control();
    let req = || request(&bytes, &inputs, &control);
    let stale = || Request {
        revision_hash: Sha256::digest(&old).into(),
        ..req()
    };
    let mut slot = None;
    assert_eq!(check_split(stale()), Err(Error::StaleRevision.into()));
    assert_eq!(execute_split(stale(), &mut slot), Err(Error::StaleRevision));
    assert!(slot.is_none());
    check_split(req()).unwrap();
    execute_split(req(), &mut slot).unwrap();
    assert_eq!(execute_split(req(), &mut slot), Err(Error::Occupied));
    let step = slot.unwrap();
    assert_eq!(step.destination, id("local"));
    assert_eq!(step.value, ["Đơn", "007", ""]);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn reject_untyped_wrong_or_extra_bindings_without_exposing_values() {
    let mut inputs = host("private", "/");
    let control = StopSignal::default().control();
    check_split(request(WIRE, &inputs, &control)).unwrap();
    inputs.insert(id("separator"), Input::Boolean(false));
    assert_eq!(
        refused(WIRE, &inputs, Error::InvalidBinding).issues,
        [BindingIssue::NotText("delimiter")]
    );
    inputs.remove(&id("separator"));
    inputs.insert(id("private"), Input::Text("private".into()));
    assert_eq!(
        refused(WIRE, &inputs, Error::InvalidBinding).issues,
        [
            BindingIssue::Missing("delimiter"),
            BindingIssue::UnexpectedInput
        ]
    );
    inputs.insert(id("separator"), Input::Text("/".into()));
    let mut slot = None;
    assert_eq!(
        execute_split(request(WIRE, &inputs, &control), &mut slot),
        Err(Error::InvalidBinding)
    );
    assert!(slot.is_none());
}

#[test]
fn exact_list_wire_only_no_fallback_between_adapters() {
    for (pointer, replacement) in [
        ("/body/0/action", json!("text.regex")),
        ("/body/0/version", json!(2)),
        (
            "/body/0/inputs/delimiter",
            json!({"kind":"variable","id":"segmentsList"}),
        ),
        (
            "/body/0/outputs",
            json!({"parts":"segmentsList","private":"segmentsList"}),
        ),
        ("/body/0/outputs", json!({"value":"segmentsList"})),
        ("/variables/2/type", json!("Text")),
        ("/variables/2/type", json!("JSON")),
        ("/variables/2/scope", json!("input")),
        ("/variables/0/type", json!("List")),
    ] {
        let mut doc: Value = serde_json::from_slice(WIRE).unwrap();
        *doc.pointer_mut(pointer).unwrap() = replacement;
        let bytes = serde_json::to_vec(&doc).unwrap();
        let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
            panic!("{pointer}")
        };
        assert_eq!(view.original_bytes(), bytes);
        refused(&bytes, &host("private", "/"), Error::InvalidBinding);
    }
    let control = StopSignal::default().control();
    let inputs = host("A/B", "/");
    let req = || request(WIRE, &inputs, &control);
    let mut text = None;
    let mut json = None;
    assert_eq!(check_bindings(req()), Err(Error::Unsupported.into()));
    assert_eq!(check_json(req()), Err(Error::Unsupported.into()));
    assert_eq!(execute(req(), &mut text), Err(Error::Unsupported));
    assert_eq!(execute_json(req(), &mut json), Err(Error::Unsupported));
    assert!(text.is_none() && json.is_none());
    refused(
        include_bytes!("../examples/text/trim.lwflow"),
        &HashMap::new(),
        Error::Unsupported,
    );
    refused(
        include_bytes!("../examples/parse_json.lwflow"),
        &HashMap::new(),
        Error::Unsupported,
    );
}

#[test]
fn stop_cancel_and_original_deadline_override_even_a_bad_delimiter() {
    let signal = StopSignal::default();
    let control = signal.control();
    let inputs = host("private", "");
    let deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    for status in [
        WaitError::TimedOut,
        WaitError::Cancelled,
        WaitError::Stopped,
    ] {
        match status {
            WaitError::Cancelled => control.cancel(),
            WaitError::Stopped => signal.stop(),
            _ => {}
        }
        let req = || Request {
            deadline,
            ..request(WIRE, &inputs, &control)
        };
        let mut slot = None;
        assert_eq!(check_split(req()), Err(Error::Wait(status).into()));
        assert_eq!(execute_split(req(), &mut slot), Err(Error::Wait(status)));
        assert!(slot.is_none());
    }
}

#[test]
fn preflight_never_caches_a_result_for_rebound_inputs_on_the_same_pin() {
    let stop = StopSignal::default();
    let control = stop.control();
    let deadline = Deadline::after(Duration::from_secs(5)).unwrap();
    let revision_hash = Sha256::digest(WIRE).into();
    let req = |inputs| Request {
        workflow: WIRE,
        inputs,
        control: &control,
        revision_hash,
        deadline,
    };

    let good = host("Đơn🧵007🧵", "🧵");
    check_split(req(&good)).unwrap();

    let mut slot = None;
    let rebound = host(&"🧵".repeat(MAX_SPLIT_PARTS), "🧵");
    assert_eq!(
        execute_split(req(&rebound), &mut slot),
        Err(Error::TooManyParts)
    );
    assert!(slot.is_none());
    let changed_delimiter = host("Đơn🧵007🧵", "");
    assert_eq!(
        execute_split(req(&changed_delimiter), &mut slot),
        Err(Error::EmptyDelimiter)
    );
    assert!(slot.is_none());

    execute_split(req(&good), &mut slot).unwrap();
    assert_eq!(slot.unwrap().value, ["Đơn", "007", ""]);

    let mut slot = None;
    stop.stop();
    assert_eq!(
        execute_split(req(&good), &mut slot),
        Err(Error::Wait(WaitError::Stopped))
    );
    assert!(slot.is_none());
}
