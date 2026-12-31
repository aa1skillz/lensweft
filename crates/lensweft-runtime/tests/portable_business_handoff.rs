//! The same controls and absolute cap survive preflight into the portable host.
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::portable_business::{
    check_bindings_for_handoff,
    host::{Aborted, Run, Terminal},
    Context, Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    ptr, thread,
    time::{Duration, Instant},
};

type Inputs = HashMap<Id, Input>;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn author() -> WorkflowDraft {
    let document = id("synthetic-document");
    let cause = id("synthetic-cause");
    let mut draft = WorkflowDraft::new(
        "Synthetic bounded handoff",
        EditorSession::new(
            WorkflowDocument::with_variables(
                document.clone(),
                1,
                vec![],
                vec![Variable {
                    id: cause.clone(),
                    name: "Synthetic cause".into(),
                    ty: Scalar::Text,
                    scope: Scope::Input,
                }],
            )
            .unwrap(),
        ),
    );
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: document,
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("synthetic-business"),
            action: Action::catalog(
                "queue.raise_business",
                1,
                Bindings {
                    inputs: [
                        ("code".into(), Input::Variable(cause)),
                        ("message".into(), Input::Text(String::new())),
                    ]
                    .into(),
                    ..Default::default()
                },
            )
            .unwrap(),
        })
        .unwrap();
    draft
}

fn select<'a>(
    wire: &'a [u8],
    inputs: &'a Inputs,
    control: &'a WaitControl,
    deadline: Deadline,
) -> Request<'a> {
    Request {
        workflow: wire,
        revision_hash: Sha256::digest(wire).into(),
        inputs,
        control,
        deadline,
    }
}

fn args() -> Inputs {
    [(id("synthetic-cause"), Input::Text("Hoá đơn khác kỳ".into()))].into()
}

#[test]
fn saved_handoff_applies_preflight_cap_and_same_identity_at_observed_eof() {
    let mut authored = author();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected.lwflow");
    authored.save_as(&path).unwrap();
    let selected = fs::read(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("the synthetic file must reopen as editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), selected);
    let args = args();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let original = Deadline::after(Duration::from_secs(70)).unwrap();
    let request = select(&selected, &args, &control, original);
    let pin = request.revision_hash;
    let before = Instant::now();
    let checked = check_bindings_for_handoff(request, Context::Isolated, &veto).unwrap();
    let after = Instant::now();
    let (request, returned_veto) = checked.into_request().unwrap();
    assert!(ptr::eq(request.workflow, &selected[..]));
    assert!(ptr::eq(request.inputs, &args));
    assert!(ptr::eq(request.control, &control));
    assert!(ptr::eq(returned_veto, &veto));
    assert_eq!(request.revision_hash, pin);
    let expires_at = request.deadline.expires_at();
    assert!(expires_at >= before + Duration::from_secs(30));
    assert!(expires_at <= after + Duration::from_secs(30));
    assert!(expires_at < original.expires_at());

    let mut run = Run::from_editor(&reopened, request, Context::Isolated, returned_veto).unwrap();
    let mut file = fs::File::open(&path).unwrap();
    let mut chunk = [0; 21];
    loop {
        let read = file.read(&mut chunk).unwrap();
        if read == 0 {
            break;
        }
        run = run.feed(&chunk[..read]).unwrap();
    }
    assert_eq!(run.finish(), Terminal::BusinessFailed);
    assert_eq!(fs::read(path).unwrap(), selected);
}

#[test]
fn earlier_deadline_never_moves_during_successful_preflight_and_handoff() {
    let selected = author().to_bytes().unwrap();
    let args = args();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let original = Deadline::after(Duration::from_secs(3)).unwrap();
    let checked = check_bindings_for_handoff(
        select(&selected, &args, &control, original),
        Context::Isolated,
        &veto,
    )
    .unwrap();
    let (request, _) = checked.into_request().unwrap();
    assert_eq!(request.deadline, original);
}

#[test]
fn retained_handoff_masks_late_stop_cancel_expiry_and_independent_veto() {
    let selected = author().to_bytes().unwrap();
    let args = args();
    for trigger in ["stop", "cancel", "expire", "veto"] {
        let stop = StopSignal::default();
        let control = stop.control();
        let veto = StopSignal::default().control();
        let original = Deadline::after(if trigger == "expire" {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(5)
        })
        .unwrap();
        let checked = check_bindings_for_handoff(
            select(&selected, &args, &control, original),
            Context::Isolated,
            &veto,
        )
        .unwrap();
        match trigger {
            "stop" => stop.stop(),
            "cancel" => control.cancel(),
            "expire" => thread::sleep(original.remaining() + Duration::from_millis(2)),
            "veto" => veto.cancel(),
            _ => unreachable!(),
        }
        assert!(matches!(checked.into_request(), Err(Aborted)), "{trigger}");
    }
}

#[test]
fn returned_business_terminals_do_not_admit_an_edited_downstream_step() {
    use lensweft_runtime::{
        portable_business::{CheckError, Refusal},
        portable_text,
    };

    for (veto_before_release, expected) in
        [(false, Terminal::BusinessFailed), (true, Terminal::Aborted)]
    {
        let dir = tempfile::tempdir().unwrap();
        let selected_path = dir.path().join("selected-business.lwflow");
        let mut draft = author();
        draft.save_as(&selected_path).unwrap();
        let selected = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(mut editor) = open(&selected_path).unwrap() else {
            panic!("expected the selected Business wire to reopen");
        };
        let args = args();
        let control = StopSignal::default().control();
        let revoke = StopSignal::default();
        let veto = revoke.control();
        let original_deadline = Deadline::after(Duration::from_secs(4)).unwrap();
        let original = select(&selected, &args, &control, original_deadline);
        let old_pin = original.revision_hash;
        let checked = check_bindings_for_handoff(original, Context::Isolated, &veto).unwrap();
        let (request, original_veto) = checked.into_request().unwrap();
        assert_eq!(request.deadline, original_deadline);
        assert!(ptr::eq(original_veto, &veto));
        let run = Run::from_editor(&editor, request, Context::Isolated, original_veto).unwrap();
        let mut bytes = Vec::new();
        fs::File::open(&selected_path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, selected);
        let candidate = run.feed(&bytes).unwrap().prepare_terminal_at_eof();
        if veto_before_release {
            revoke.stop();
        }
        let terminal = candidate.release();
        assert_eq!(terminal, expected);
        let masked = if veto_before_release {
            "Aborted"
        } else {
            "BusinessFailed"
        };
        assert_eq!(format!("{terminal:?}"), masked);

        // Edit only after that one-shot intake returned its terminal. These
        // reads/refusals are separate admission probes, not graph continuation.
        let workflow = id("synthetic-document");
        let business = id("synthetic-business");
        let tail = id("synthetic-downstream-trim");
        let output = id("synthetic-local-output");
        let revision = editor.editor().document().revision();
        editor
            .dispatch(Command::InsertActionWithLocals {
                slot: InsertionSlot {
                    workflow: workflow.clone(),
                    revision,
                    scope: vec![],
                    left: Some(business.clone()),
                    right: None,
                },
                node_id: tail.clone(),
                action: Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("  synthetic tail text  ".into()))]
                            .into(),
                        outputs: [("text".into(), output.clone())].into(),
                    },
                )
                .unwrap(),
                variables: vec![Variable {
                    id: output,
                    name: "Synthetic local output".into(),
                    ty: Scalar::Text,
                    scope: Scope::Local,
                }],
            })
            .unwrap();
        let edited_path = dir.path().join("edited-with-tail.lwflow");
        editor.save_as(&edited_path).unwrap();
        let edited_wire = fs::read(&edited_path).unwrap();
        let OpenedWorkflow::Editable(mut edited) = open(&edited_path).unwrap() else {
            panic!("expected the edited Business and Text wire to reopen");
        };
        assert_eq!(edited.to_bytes().unwrap(), edited_wire);
        let body = edited.editor().document().body();
        assert_eq!(
            body.iter().map(|node| node.id()).collect::<Vec<_>>(),
            [&business, &tail]
        );

        // Independent live controls: the previous attempt's veto cannot
        // explain either of the two refusals on the edited wire.
        let probe = StopSignal::default().control();
        let probe_veto = StopSignal::default().control();
        let probe_deadline = Deadline::after(Duration::from_secs(4)).unwrap();
        let current = || select(&edited_wire, &args, &probe, probe_deadline);
        let mut old = current();
        assert_ne!(old.revision_hash, old_pin);
        old.revision_hash = old_pin;
        assert!(matches!(
            check_bindings_for_handoff(old, Context::Isolated, &probe_veto),
            Err(CheckError {
                reason: Refusal::StaleRevision,
                issue: None
            })
        ));
        assert!(matches!(
            check_bindings_for_handoff(current(), Context::Isolated, &probe_veto),
            Err(CheckError {
                reason: Refusal::Unsupported,
                issue: None
            })
        ));
        assert!(matches!(
            Run::from_editor(&edited, current(), Context::Isolated, &probe_veto),
            Err(Aborted)
        ));

        let no_text_inputs = Inputs::new();
        let mut slot = None;
        assert_eq!(
            portable_text::execute(
                select(&edited_wire, &no_text_inputs, &probe, probe_deadline),
                &mut slot
            ),
            Err(portable_text::Error::Unsupported)
        );
        assert!(slot.is_none());

        // Structural refusal is not a broken Text binding. Remove Business
        // in an independent counterfactual draft and only preflight its tail.
        edited
            .dispatch(Command::DeleteAction {
                workflow,
                revision: edited.editor().document().revision(),
                scope: vec![],
                node_id: business,
            })
            .unwrap();
        assert_eq!(edited.editor().document().body()[0].id(), &tail);
        let standalone = edited.to_bytes().unwrap();
        assert_eq!(
            portable_text::check_bindings(select(
                &standalone,
                &no_text_inputs,
                &probe,
                probe_deadline
            )),
            Ok(())
        );
        assert!(slot.is_none());
        assert_eq!(format!("{terminal:?}"), masked);
        assert_eq!(fs::read(selected_path).unwrap(), selected);
        assert_eq!(fs::read(edited_path).unwrap(), edited_wire);
    }
}

#[test]
fn late_checked_handoffs_preserve_original_selection_and_cutoff() {
    use lensweft_editor::Orientation;

    let tmp = tempfile::tempdir().unwrap();
    let old_path = tmp.path().join("initial.lwflow");
    let mut draft = author();
    draft.save_as(&old_path).unwrap();
    let selected = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let inputs = args();

    let old_control = StopSignal::default().control();
    let old_veto = StopSignal::default().control();
    let old_deadline = Deadline::after(Duration::from_secs(4)).unwrap();
    let old_ticket = check_bindings_for_handoff(
        select(&selected, &inputs, &old_control, old_deadline),
        Context::Isolated,
        &old_veto,
    )
    .unwrap();

    // A normal editor layout change retains the document counter but
    // produces different valid bytes. The old ticket does not follow it.
    draft
        .dispatch(Command::SetOrientation(Orientation::Horizontal))
        .unwrap();
    assert_eq!(draft.editor().document().revision(), revision);
    let new_path = tmp.path().join("reseated.lwflow");
    draft.save_as(&new_path).unwrap();
    let current = draft.to_bytes().unwrap();
    assert_ne!(selected, current);
    let OpenedWorkflow::Editable(reopened) = open(&new_path).unwrap() else {
        panic!("the changed Business draft must reopen editable");
    };
    assert_eq!(reopened.editor().document().revision(), revision);
    assert_eq!(reopened.to_bytes().unwrap(), current);

    // The fulfilled, still-live callback does not confer admission for the
    // changed source, even though its document counter is unchanged.
    let (previous_request, previous_veto) = old_ticket.into_request().unwrap();
    assert_eq!(previous_request.deadline, old_deadline);
    assert!(ptr::eq(previous_request.workflow, &selected[..]));
    assert!(ptr::eq(previous_veto, &old_veto));
    assert!(matches!(
        Run::from_editor(
            &reopened,
            previous_request,
            Context::Isolated,
            previous_veto
        ),
        Err(Aborted)
    ));
    assert_eq!(old_control.check(), Ok(()));
    assert_eq!(old_veto.check(), Ok(()));

    // Separate synthetic reservations, not retries of the refused request:
    // the delayed one keeps its own original cutoff while the current one
    // reaches the real isolated adapter and returns a masked terminal.
    let delayed_control = StopSignal::default().control();
    let delayed_veto = StopSignal::default().control();
    let cutoff = Deadline::after(Duration::from_millis(850)).unwrap();
    let delayed = check_bindings_for_handoff(
        select(&selected, &inputs, &delayed_control, cutoff),
        Context::Isolated,
        &delayed_veto,
    )
    .unwrap();

    let fresh_control = StopSignal::default().control();
    let fresh_veto = StopSignal::default().control();
    let fresh_deadline = Deadline::after(Duration::from_secs(4)).unwrap();
    let current_ticket = check_bindings_for_handoff(
        select(&current, &inputs, &fresh_control, fresh_deadline),
        Context::Isolated,
        &fresh_veto,
    )
    .unwrap();
    let (current_request, current_veto) = current_ticket.into_request().unwrap();
    assert_eq!(current_request.deadline, fresh_deadline);
    assert!(ptr::eq(current_request.control, &fresh_control));
    assert!(ptr::eq(current_veto, &fresh_veto));
    let run =
        Run::from_editor(&reopened, current_request, Context::Isolated, current_veto).unwrap();
    let mut received = Vec::new();
    fs::File::open(&new_path)
        .unwrap()
        .read_to_end(&mut received)
        .unwrap();
    assert_eq!(received, current);
    let terminal = run
        .feed(&received)
        .unwrap()
        .prepare_terminal_at_eof()
        .release();
    assert_eq!(terminal, Terminal::BusinessFailed);

    // Measure a genuine elapsed cutoff, not a simulated worker or an ACK.
    thread::sleep(cutoff.remaining());
    assert!(cutoff.remaining().is_zero());
    assert_eq!(delayed_control.check(), Ok(()));
    assert_eq!(delayed_veto.check(), Ok(()));
    assert!(matches!(delayed.into_request(), Err(Aborted)));
    assert_eq!(format!("{terminal:?}"), "BusinessFailed");
    assert_eq!(fs::read(old_path).unwrap(), selected);
    assert_eq!(fs::read(new_path).unwrap(), current);
}
