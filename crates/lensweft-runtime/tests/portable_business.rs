//! Pure host calls against the actual editor wire. No queue, grants or Studio.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::{
    portable_business::{execute, BusinessException, Context, Outcome, Refusal, Request},
    portable_text::{self, MAX_TEXT_BYTES},
    simulation::{Plan, Problem},
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, time::Duration};

const KEY: &str = "queue.raise_business";
type Inputs = HashMap<Id, Input>;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn literal(s: &str) -> Input {
    Input::Text(s.into())
}
fn draft(code: Input, message: Option<Input>) -> WorkflowDraft {
    let sources = ["reason", "detail"].map(|key| Variable {
        id: id(key),
        name: key.into(),
        ty: Scalar::Text,
        scope: Scope::Input,
    });
    let doc = WorkflowDocument::with_variables(id("audit"), 1, vec![], sources.into()).unwrap();
    let mut d = WorkflowDraft::new("Synthetic input audit", EditorSession::new(doc));
    let mut b = Bindings::default();
    b.inputs.insert("code".into(), code);
    if let Some(message) = message {
        b.inputs.insert("message".into(), message);
    }
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("audit"),
            revision: 1,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("private_node"),
        action: Action::catalog(KEY, 1, b).unwrap(),
    })
    .unwrap();
    d
}
fn request<'a>(wire: &'a [u8], inputs: &'a Inputs, control: &'a WaitControl) -> Request<'a> {
    Request {
        workflow: wire,
        revision_hash: Sha256::digest(wire).into(),
        inputs,
        control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    }
}
fn run(wire: &[u8], inputs: &Inputs) -> Outcome {
    execute(
        request(wire, inputs, &StopSignal::default().control()),
        Context::Isolated,
    )
}
fn raised(outcome: Outcome) -> BusinessException {
    assert_eq!(
        format!("{outcome:?}"),
        "Raised(BusinessException(<redacted>))"
    );
    let Outcome::Raised(signal) = outcome else {
        panic!("expected a business exception")
    };
    signal
}

#[test]
fn saved_missing_identifier_exception_is_terminal_and_never_a_simulation_or_text_step() {
    let mut d = draft(literal("MISSING_ID"), None);
    let original = d.editor().document().clone();
    d.dispatch(Command::SetBinding {
        workflow: id("audit"),
        revision: 2,
        node_id: id("private_node"),
        binding: Binding::Field {
            action: KEY.into(),
            version: 1,
            change: Change::Input {
                key: "message".into(),
                value: Some(Input::Variable(id("detail"))),
            },
        },
    })
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("missing-id.lwflow");
    d.save_as(&path).unwrap();
    let wire = fs::read(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.editor().document(), d.editor().document());
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let inputs = Inputs::from([(id("detail"), literal("Private synthetic record\nrow 7"))]);
    let signal = raised(run(&wire, &inputs));
    assert!(signal.matches_code("MISSING_ID"));
    assert!(!signal.matches_code("missing_id"));
    assert!(signal.message_supplied());
    assert_eq!(availability(KEY, Some(1)), Availability::Unsupported);
    assert_eq!(
        Plan::validate(reopened.editor().document(), &[]).unwrap_err(),
        Problem::Unsupported(id("private_node"), KEY)
    );
    let mut slot = None;
    assert_eq!(
        portable_text::execute(
            request(&wire, &inputs, &StopSignal::default().control()),
            &mut slot
        ),
        Err(portable_text::Error::Unsupported)
    );
    assert!(slot.is_none());
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().document().body(), original.body());
    assert!(!raised(run(&d.to_bytes().unwrap(), &Inputs::new())).message_supplied());
    assert_eq!(fs::read(&path).unwrap(), wire);
}

#[test]
fn resolves_exact_typed_inputs_and_discards_message_contents() {
    let wire = draft(
        Input::Variable(id("reason")),
        Some(Input::Variable(id("detail"))),
    )
    .to_bytes()
    .unwrap();
    let code = " Mã-Đơn ";
    let reason = (id("reason"), literal(code));
    let detail = (id("detail"), literal(""));
    let args = Inputs::from([reason.clone(), detail.clone()]);
    let signal = raised(run(&wire, &args));
    assert!(signal.matches_code(code));
    assert!(!signal.matches_code(code.trim()));
    assert!(signal.message_supplied());
    let changed = Inputs::from([reason.clone(), (id("detail"), literal("redacted\nprivate"))]);
    assert_eq!(raised(run(&wire, &changed)), signal);
    for bad in [
        Inputs::from([reason.clone()]),
        Inputs::from([detail.clone(), (id("wrong"), literal(code))]),
        Inputs::from([reason.clone(), detail.clone(), (id("extra"), literal("x"))]),
        Inputs::from([reason.clone(), (id("detail"), Input::Boolean(false))]),
        Inputs::from([
            detail.clone(),
            (id("reason"), Input::FilePath("not text".into())),
        ]),
        Inputs::from([detail, (id("reason"), Input::Variable(id("detail")))]),
    ] {
        assert_eq!(run(&wire, &bad), Outcome::Refused(Refusal::InvalidBinding));
    }
    let reused = draft(
        Input::Variable(id("reason")),
        Some(Input::Variable(id("reason"))),
    )
    .to_bytes()
    .unwrap();
    assert_eq!(raised(run(&reused, &Inputs::from([reason]))), signal);
}

#[test]
fn unresolved_effects_wrong_pins_or_steps_cannot_be_misclassified_as_business_failures() {
    let wire = draft(literal("A"), None).to_bytes().unwrap();
    let missing = Inputs::new();
    let control = StopSignal::default().control();
    for context in [Context::Unknown, Context::Unresolved] {
        assert_eq!(
            execute(request(&wire, &missing, &control), context),
            Outcome::Refused(Refusal::UnverifiedEffects)
        );
    }
    let edited = draft(literal("B"), None).to_bytes().unwrap();
    assert_eq!(
        execute(
            Request {
                workflow: &edited,
                ..request(&wire, &missing, &control)
            },
            Context::Isolated
        ),
        Outcome::Refused(Refusal::StaleRevision)
    );
    let mut doc: Value = serde_json::from_slice(&wire).unwrap();
    let mut other = doc["body"][0].clone();
    other["id"] = json!("other");
    doc["body"].as_array_mut().unwrap().push(other);
    for bytes in [
        serde_json::to_vec(&doc).unwrap(),
        include_bytes!("../examples/text/trim.lwflow").to_vec(),
    ] {
        assert_eq!(
            run(&bytes, &missing),
            Outcome::Refused(Refusal::Unsupported)
        );
    }
}

#[test]
fn no_policy_retry_output_or_invalid_scope_is_admitted() {
    let wire = draft(Input::Variable(id("reason")), None)
        .to_bytes()
        .unwrap();
    let args = Inputs::from([(id("reason"), literal("MISSING_ID"))]);
    for (key, value) in [
        ("/variables/0/scope", json!("local")),
        ("/variables/0/type", json!("Boolean")),
        ("/body/0/version", json!(2)),
        ("/body/0/inputs", json!({})),
        ("/body/0/outputs", json!({"value":"detail"})),
        (
            "/body/0/inputs/code",
            json!({"kind":"expression","value":"private"}),
        ),
    ] {
        let mut doc: Value = serde_json::from_slice(&wire).unwrap();
        *doc.pointer_mut(key).unwrap() = value;
        assert_eq!(
            run(&serde_json::to_vec(&doc).unwrap(), &args),
            Outcome::Refused(Refusal::InvalidBinding)
        );
    }
    for (key, value) in [("policy", json!({"retry":true})), ("disabled", json!(true))] {
        let mut doc: Value = serde_json::from_slice(&wire).unwrap();
        doc["body"][0][key] = value;
        assert_eq!(
            run(&serde_json::to_vec(&doc).unwrap(), &args),
            Outcome::Refused(Refusal::InvalidBinding)
        );
    }
}

#[test]
fn utf8_budgets_apply_even_to_discarded_details() {
    let wire = draft(
        Input::Variable(id("reason")),
        Some(Input::Variable(id("detail"))),
    )
    .to_bytes()
    .unwrap();
    let valid = "💡".repeat(MAX_TEXT_BYTES / 4);
    let too_long = format!("{valid}x");
    let outcome = |code: &str, detail: &str| {
        run(
            &wire,
            &Inputs::from([
                (id("reason"), literal(code)),
                (id("detail"), literal(detail)),
            ]),
        )
    };
    assert!(raised(outcome(&valid, &valid)).matches_code(&valid));
    for blank in ["", " \t\u{a0}\u{3000}"] {
        assert_eq!(outcome(blank, ""), Outcome::Refused(Refusal::BlankCode));
    }
    for (code, detail) in [(&too_long, &valid), (&valid, &too_long)] {
        assert_eq!(outcome(code, detail), Outcome::Refused(Refusal::TooLarge));
    }
    assert_eq!(
        run(&vec![b' '; MAX_WORKFLOW_BYTES + 1], &Inputs::new()),
        Outcome::Refused(Refusal::TooLarge)
    );
}

#[test]
fn original_deadline_cancel_and_stop_precede_the_signal() {
    let wire = draft(literal("reason"), None).to_bytes().unwrap();
    let stop = StopSignal::default();
    let control = stop.control();
    let deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(deadline.remaining());
    let check = |why| {
        assert_eq!(
            execute(
                Request {
                    deadline,
                    ..request(&wire, &Inputs::new(), &control)
                },
                Context::Isolated
            ),
            Outcome::Refused(Refusal::Wait(why))
        )
    };
    check(WaitError::TimedOut);
    control.cancel();
    check(WaitError::Cancelled);
    stop.stop();
    check(WaitError::Stopped);
}
