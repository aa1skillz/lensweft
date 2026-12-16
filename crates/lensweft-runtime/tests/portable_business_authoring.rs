use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::portable_business::{
    authoring::{inspect, Field, HostInputs, Issue, Status},
    execute,
    host::{Aborted, Run, Terminal},
    Context, Outcome, Refusal, Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, time::Duration};

const ACTION: &str = "queue.raise_business";
const DOCUMENT: &str = "synthetic_private_invoice";
const NODE: &str = "synthetic_private_action";
const CAUSE: &str = "host_cause_not_public";
const DETAIL: &str = "host_detail_not_public";
const NOTE: &str = "SYNTHETIC_PRIVATE_NOTE";
const CODE: &str = " Hoá đơn khác kỳ ";

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn text(s: &str) -> Input {
    Input::Text(s.into())
}

fn draft(code: Input, message: Option<Input>) -> WorkflowDraft {
    let variables = [CAUSE, DETAIL].map(|key| Variable {
        id: id(key),
        name: format!("Synthetic {key}"),
        ty: Scalar::Text,
        scope: Scope::Input,
    });
    let source =
        WorkflowDocument::with_variables(id(DOCUMENT), 4, vec![], variables.into()).unwrap();
    let mut editor = WorkflowDraft::new("Synthetic invoice review", EditorSession::new(source));
    let mut bindings = Bindings::default();
    bindings.inputs.insert("code".into(), code);
    if let Some(message) = message {
        bindings.inputs.insert("message".into(), message);
    }
    editor
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id(DOCUMENT),
                revision: 4,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id(NODE),
            action: Action::catalog(ACTION, 1, bindings).unwrap(),
        })
        .unwrap();
    editor
}

fn change(draft: &mut WorkflowDraft, key: &str, value: Input) {
    draft
        .dispatch(Command::SetBinding {
            workflow: id(DOCUMENT),
            revision: draft.editor().document().revision(),
            node_id: id(NODE),
            binding: Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: Change::Input {
                    key: key.into(),
                    value: Some(value),
                },
            },
        })
        .unwrap();
}

fn request<'a>(
    bytes: &'a [u8],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
) -> Request<'a> {
    Request {
        workflow: bytes,
        revision_hash: Sha256::digest(bytes).into(),
        inputs,
        control,
        deadline: Deadline::after(Duration::from_secs(3)).unwrap(),
    }
}

#[test]
fn authored_binding_changes_save_reopen_and_undo_without_exposing_reference() {
    let mut editor = draft(text(CODE), None);
    assert_eq!(inspect(&editor), Ok(Status::LiteralBindingsValid));
    change(&mut editor, "code", Input::Variable(id(CAUSE)));
    assert_eq!(
        inspect(&editor),
        Ok(Status::NeedsHostInputs(HostInputs::Code))
    );
    change(&mut editor, "message", Input::Variable(id(CAUSE)));
    assert_eq!(
        inspect(&editor),
        Ok(Status::NeedsHostInputs(HostInputs::SharedCodeAndMessage))
    );

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("invoice.lwflow");
    editor.save_as(&path).unwrap();
    let exactly = fs::read(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!()
    };
    let orig_revision = editor.editor().document().revision();
    assert_eq!(reopened.editor().document(), editor.editor().document());
    assert_eq!(
        format!("{:?}", inspect(&reopened)),
        "Ok(NeedsHostInputs(SharedCodeAndMessage))"
    );
    assert_eq!(reopened.to_bytes().unwrap(), exactly);

    change(&mut editor, "message", Input::Variable(id(DETAIL)));
    assert_eq!(
        inspect(&editor),
        Ok(Status::NeedsHostInputs(HostInputs::SeparateCodeAndMessage))
    );
    editor.dispatch(Command::Undo).unwrap();
    assert!(editor.editor().document().revision() > orig_revision);
    assert_eq!(inspect(&editor), inspect(&reopened));
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(
        inspect(&editor),
        Ok(Status::NeedsHostInputs(HostInputs::Code))
    );
    assert_eq!(fs::read(path).unwrap(), exactly);
}

#[test]
fn fixed_field_diagnostics_do_not_substitute_or_report_host_values() {
    let waiting = draft(text(CODE), Some(Input::Variable(id(DETAIL))));
    assert_eq!(
        inspect(&waiting),
        Ok(Status::NeedsHostInputs(HostInputs::Message))
    );
    let bytes = waiting.to_bytes().unwrap();
    let stop = StopSignal::default();
    let control = stop.control();
    let mut args = HashMap::new();
    assert_eq!(
        execute(request(&bytes, &args, &control), Context::Isolated),
        Outcome::Refused(Refusal::InvalidBinding)
    );
    args.insert(id(DETAIL), text(NOTE));
    let outcome = execute(request(&bytes, &args, &control), Context::Isolated);
    assert_eq!(
        format!("{outcome:?}"),
        "Raised(BusinessException(<redacted>))"
    );
    assert_eq!(
        inspect(&waiting),
        Ok(Status::NeedsHostInputs(HostInputs::Message))
    );

    let lit = draft(text(&"đ".repeat(4097)), Some(text(NOTE)));
    assert_eq!(format!("{:?}", inspect(&lit)), "Err(TooLong(Code))");
    let blank = draft(text(" \u{3000}"), Some(text("")));
    assert_eq!(format!("{:?}", inspect(&blank)), "Err(BlankCode)");
    let max = draft(text(&"đ".repeat(4096)), Some(text("")));
    assert_eq!(inspect(&max), Ok(Status::LiteralBindingsValid));
}

#[test]
fn same_leaf_validation_order_masks_bad_draft_and_preserves_stop_and_pin() {
    let editor = draft(text(" \u{3000}"), Some(text(&"đ".repeat(4097))));
    let bytes = editor.to_bytes().unwrap();
    let args = HashMap::new();
    let stop = StopSignal::default();
    let control = stop.control();
    assert_eq!(inspect(&editor), Err(Issue::TooLong(Field::Message)));
    assert_eq!(
        execute(request(&bytes, &args, &control), Context::Isolated),
        Outcome::Refused(Refusal::TooLarge)
    );
    let mut stale = request(&bytes, &args, &control);
    stale.revision_hash[0] ^= 1;
    assert_eq!(
        execute(stale, Context::Isolated),
        Outcome::Refused(Refusal::StaleRevision)
    );
    stop.stop();
    assert_eq!(
        execute(request(&bytes, &args, &control), Context::Isolated),
        Outcome::Refused(Refusal::Wait(WaitError::Stopped))
    );
    assert_eq!(inspect(&editor), Err(Issue::TooLong(Field::Message)));

    let mut multiple = draft(text(CODE), None);
    multiple
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id(DOCUMENT),
                revision: 5,
                scope: vec![],
                left: Some(id(NODE)),
                right: None,
            },
            node_id: id("synthetic_follow_on"),
            action: Action::Log {
                message: NOTE.into(),
            },
        })
        .unwrap();
    assert_eq!(inspect(&multiple), Err(Issue::UnsupportedShape));
}

#[test]
fn unchanged_masked_authoring_status_cannot_carry_an_old_host_approval() {
    fn must_refuse(run: Result<Run<'_>, Aborted>) {
        match run {
            Err(refusal) => assert_eq!(format!("{refusal:?}"), "Aborted"),
            Ok(_) => panic!("a passive authoring diagnostic must not authorize intake"),
        }
    }

    let shared = |key: &str| Input::Variable(id(key));
    let mut editor = draft(shared(CAUSE), Some(shared(CAUSE)));
    let root = tempfile::tempdir().unwrap();
    let original_path = root.path().join("original.lwflow");
    editor.save_as(&original_path).unwrap();
    let original = editor.to_bytes().unwrap();
    let previous_inputs = HashMap::from([(id(CAUSE), text(NOTE))]);
    let diagnostic = Ok(Status::NeedsHostInputs(HostInputs::SharedCodeAndMessage));
    assert_eq!(inspect(&editor), diagnostic);
    assert_eq!(fs::read(&original_path).unwrap(), original);

    // The public shape is identical, but the actual host binding changes
    // from one declared Text input to another via normal editor operations.
    change(&mut editor, "code", shared(DETAIL));
    change(&mut editor, "message", shared(DETAIL));
    let edited_path = root.path().join("current.lwflow");
    editor.save_as(&edited_path).unwrap();
    let independently_selected = editor.to_bytes().unwrap();
    assert_ne!(independently_selected, original);
    let OpenedWorkflow::Editable(reopened) = open(&edited_path).unwrap() else {
        panic!("the edited workflow must reopen editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), independently_selected);
    assert_eq!(inspect(&reopened), diagnostic);
    assert_eq!(
        format!("{:?}", inspect(&reopened)),
        "Ok(NeedsHostInputs(SharedCodeAndMessage))"
    );

    let current_inputs = HashMap::from([(id(DETAIL), text(NOTE))]);
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    // Isolate the two conditions: current typed inputs with an old pin, then
    // current pin with the previous one-value Text map. Neither may intake.
    must_refuse(Run::from_editor(
        &reopened,
        request(&original, &current_inputs, &control),
        Context::Isolated,
        &veto,
    ));
    must_refuse(Run::from_editor(
        &reopened,
        request(&independently_selected, &previous_inputs, &control),
        Context::Isolated,
        &veto,
    ));
    must_refuse(Run::from_editor(
        &reopened,
        request(&independently_selected, &current_inputs, &control),
        Context::Unresolved,
        &veto,
    ));

    // Two separately admitted synthetic fixtures, never a retry of the same
    // invocation. Their identical authoring reports cannot release a status.
    for (veto_at_release, expected) in
        [(false, Terminal::BusinessFailed), (true, Terminal::Aborted)]
    {
        let control = StopSignal::default().control();
        let revocation = StopSignal::default();
        let veto = revocation.control();
        let admitted = Run::from_editor(
            &reopened,
            request(&independently_selected, &current_inputs, &control),
            Context::Isolated,
            &veto,
        )
        .unwrap();
        let received = fs::read(&edited_path).unwrap();
        assert_eq!(received, independently_selected);
        let candidate = admitted.feed(&received).unwrap().prepare_terminal_at_eof();
        assert_eq!(inspect(&reopened), diagnostic);
        if veto_at_release {
            revocation.stop();
        }
        let terminal = candidate.release();
        assert_eq!(terminal, expected);
        assert_eq!(
            format!("{terminal:?}"),
            if veto_at_release {
                "Aborted"
            } else {
                "BusinessFailed"
            },
        );
    }
    assert_eq!(fs::read(original_path).unwrap(), original);
}
