use super::*;
use lensweft_catalog::{availability, Availability, ENTRIES};
use lensweft_editor::{
    workflow::WorkflowDraft, Binding as EditorBinding, Bindings, Change, Command, EditorSession,
    Id, Input, InsertionSlot, WorkflowDocument,
};
use lensweft_wait::StopSignal;
use serde_json::Value;
use std::time::Duration;

fn budget() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn authored(action: &str, fields: &[(&str, &str)]) -> WorkflowDraft {
    let doc = WorkflowDocument::new(id("demo"), 6, vec![]).unwrap();
    let mut draft = WorkflowDraft::new("Test", EditorSession::new(doc));
    let bindings = Bindings {
        inputs: fields
            .iter()
            .map(|&(key, text)| (key.into(), Input::Text(text.into())))
            .collect(),
        ..Default::default()
    };
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("demo"),
                revision: 6,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("log_1"),
            action: Action::catalog(action, 1, bindings).unwrap(),
        })
        .unwrap();
    draft
}

fn fixture(message: &str) -> Vec<u8> {
    authored("system.log", &[("message", message)])
        .to_bytes()
        .unwrap()
}

fn trace(workflow: Vec<u8>) -> RunTrace {
    RunTrace {
        run: 17,
        unresolved_effect: false,
        attempt: 1,
        workflow,
        profile: Profile {
            run_trace: true,
            ..Profile::default()
        },
        lines: vec![],
    }
}

#[test]
fn round_trip_dispatch_uses_the_pinned_typed_edit_even_after_undo() {
    let mut draft = authored("system.log", &[("message", "before")]);
    let public = "Đã lưu";
    draft
        .dispatch(Command::SetBinding {
            workflow: id("demo"),
            revision: 7,
            node_id: id("log_1"),
            binding: EditorBinding::Field {
                action: "system.log".into(),
                version: 1,
                change: Change::Input {
                    key: "message".into(),
                    value: Some(Input::Text(public.into())),
                },
            },
        })
        .unwrap();
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("expected editable log");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
    let mut run = trace(reopened.to_bytes().unwrap());
    run.profile.public_literal = Some(public);
    let control = StopSignal::default().control();
    let prepared = run.prepare(2, budget(), &control).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().revision(), 9);
    prepared.dispatch().unwrap();
    assert_eq!(run.lines.len(), 1);
    let event: Value = serde_json::from_str(&run.lines[0]).unwrap();
    assert_eq!(
        event,
        json!({"run":17,"revision":8,"node_path":["demo","log_1"],
        "iteration":2,"attempt":1,"seq":1,"message":public})
    );
}

#[test]
fn editable_generic_actions_with_message_fields_are_never_dispatched() {
    let control = StopSignal::default().control();
    for (action, required, refusal) in [
        ("system.notify", "title", Refusal::Capability),
        ("queue.raise_business", "code", Refusal::Unsupported),
    ] {
        let draft = authored(action, &[(required, "test"), ("message", "same")]);
        let mut run = trace(draft.to_bytes().unwrap());
        assert!(matches!(
            decode(&run.workflow),
            Ok(OpenedWorkflow::Editable(_))
        ));
        assert_eq!(run.dispatch(0, budget(), &control), Err(refusal));
        assert!(run.lines.is_empty());
    }
}

#[test]
fn only_log_v1_passes_the_static_allowlist() {
    let mut count = 0;
    for entry in ENTRIES {
        if let Kind::Action(action) = &entry.kind {
            count += 1;
            assert_eq!(
                check_action(entry.id, action.version).is_ok(),
                (entry.id, action.version) == ("system.log", 1)
            );
        }
    }
    assert_eq!(count, 152);
    assert_eq!(
        availability("system.log", Some(1)),
        Availability::Unsupported
    );
    assert_eq!(check_action("csv.read", 1), Err(Refusal::Capability));
    for (id, version) in [("http.request", 1), ("system.log", 2), ("unknown", 1)] {
        assert!(check_action(id, version).is_err());
    }
}

#[test]
fn invalid_or_unverified_inputs_never_append() {
    let control = StopSignal::default().control();
    for (path, replacement) in [
        ("/action", json!("csv.read")),
        ("/version", json!(2)),
        ("/inputs/message", json!({"kind":"variable","id":"secret"})),
        ("/inputs/message/value/type", json!("CredentialRef")),
        ("/inputs/message/value/value", json!(3)),
        ("/inputs/message/value/value", json!("")),
        ("/inputs/message/value/value", json!("  \t")),
        ("/inputs/message", json!({"kind":"expression","ast":{}})),
        ("/inputs/message/value/value", json!("x".repeat(4097))),
        ("/outputs", json!({"message":"var"})),
    ] {
        let mut doc: Value = serde_json::from_slice(&fixture("ok")).unwrap();
        *doc["body"][0].pointer_mut(path).unwrap() = replacement;
        let mut run = trace(serde_json::to_vec(&doc).unwrap());
        assert!(matches!(
            run.prepare(0, budget(), &control),
            Err(Refusal::InvalidInput)
        ));
        assert!(run.lines.is_empty());
    }
    let mut run = trace(fixture("ok"));
    run.profile = Profile::default();
    assert_eq!(run.dispatch(0, budget(), &control), Err(Refusal::Disabled));
    assert!(run.lines.is_empty());
}

#[test]
fn declared_text_input_does_not_authorize_variable_resolution() {
    let mut doc: Value = serde_json::from_slice(&fixture("ok")).unwrap();
    doc["variables"] = json!([{"id":"src","name":"Source","scope":"input","type":"Text"}]);
    doc["body"][0]["inputs"]["message"] = json!({"kind":"variable","id":"src"});
    let mut run = trace(serde_json::to_vec(&doc).unwrap());
    let control = StopSignal::default().control();
    assert!(matches!(
        run.prepare(0, budget(), &control),
        Err(Refusal::InvalidInput)
    ));
    assert!(run.lines.is_empty());
}

#[test]
fn stop_and_timeout_veto_even_a_prepared_line() {
    let stop = StopSignal::default();
    let control = stop.control();
    let mut run = trace(fixture("ok"));
    let deadline = budget();
    run.dispatch(0, deadline, &control).unwrap();
    let pending = run.prepare(1, deadline, &control).unwrap();
    control.cancel();
    assert_eq!(pending.dispatch(), Err(Refusal::Wait(WaitError::Cancelled)));
    let other = stop.control();
    let pending = run.prepare(1, deadline, &other).unwrap();
    stop.stop();
    assert!(matches!(
        pending.dispatch(),
        Err(Refusal::Wait(WaitError::Stopped))
    ));
    assert_eq!(
        run.dispatch(1, deadline, &control),
        Err(Refusal::Wait(WaitError::Stopped))
    );
    let fresh = StopSignal::default().control();
    let expired = Deadline::after(Duration::from_millis(50)).unwrap();
    let pending = run.prepare(1, expired, &fresh).unwrap();
    std::thread::sleep(expired.remaining());
    assert!(matches!(
        pending.dispatch(),
        Err(Refusal::Wait(WaitError::TimedOut))
    ));
    assert_eq!(
        run.dispatch(1, expired, &fresh),
        Err(Refusal::Wait(WaitError::TimedOut))
    );
    assert_eq!(run.lines.len(), 1);
}

#[test]
fn only_explicit_public_text_is_visible_and_cannot_forge_lines() {
    let control = StopSignal::default().control();
    let public = "Đỗ\r\n\0\u{1b}\u{85}\u{2028}\u{202e}end";
    let mut run = trace(fixture(public));
    run.profile.public_literal = Some(public);
    run.dispatch(3, budget(), &control).unwrap();
    assert_eq!(run.lines[0].lines().count(), 1);
    let event: Value = serde_json::from_str(&run.lines[0]).unwrap();
    assert_eq!(
        event,
        json!({"run":17,"revision":7,"node_path":["demo","log_1"],
        "iteration":3,"attempt":1,"seq":1,"message":"Đỗ�������end"})
    );
    let mut secret = trace(fixture("synthetic-secret\nverified"));
    secret.dispatch(0, budget(), &control).unwrap();
    assert!(!secret.lines[0].contains("synthetic-secret"));
    assert!(secret.lines[0].contains("[redacted]"));
}

#[test]
fn restart_and_torn_trace_cannot_clear_unknown_or_drive_progress() {
    let control = StopSignal::default().control();
    let mut first = trace(fixture("same"));
    for iteration in [0, 1] {
        first.dispatch(iteration, budget(), &control).unwrap();
    }
    let mut bytes = first.lines.concat().into_bytes();
    bytes.truncate(bytes.len() - 3);
    let mut lines = bytes.split(|b| *b == b'\n');
    let previous: Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
    assert!(serde_json::from_slice::<Value>(lines.next().unwrap()).is_err());

    // The caller supplies attempt identity and uncertainty independently of diagnostics.
    let mut next = trace(fixture("same"));
    next.attempt = 2;
    next.unresolved_effect = true;
    assert_eq!(
        next.dispatch(0, budget(), &control),
        Err(Refusal::UnresolvedEffect)
    );
    assert!(next.lines.is_empty());
    assert!(next.unresolved_effect);

    // Separate clean restart fixture, explicitly invoked, never automatically replayed.
    let mut clean = trace(fixture("same"));
    clean.attempt = 2;
    clean.dispatch(0, budget(), &control).unwrap();
    clean.dispatch(0, budget(), &control).unwrap();
    let duplicate: Value = serde_json::from_str(&clean.lines[0]).unwrap();
    let repeated: Value = serde_json::from_str(&clean.lines[1]).unwrap();
    for key in ["node_path", "iteration", "revision", "run", "seq"] {
        assert_eq!(previous[key], duplicate[key]);
    }
    assert_ne!(previous["attempt"], duplicate["attempt"]);
    assert_eq!(repeated["seq"], 2);
}

#[test]
fn full_trace_refuses_without_overwriting_or_replaying() {
    let control = StopSignal::default().control();
    let mut run = trace(fixture("bounded"));
    let deadline = budget();
    for iteration in 0..256 {
        run.dispatch(iteration, deadline, &control).unwrap();
    }
    let before = run.lines.clone();
    assert_eq!(run.dispatch(256, deadline, &control), Err(Refusal::Full));
    assert_eq!(run.lines, before);
    let last: Value = serde_json::from_str(&run.lines[255]).unwrap();
    assert_eq!(last["iteration"], 255);
    assert_eq!(last["seq"], 256);
}
