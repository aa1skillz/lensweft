//! Checks for the private trusted-input preflight, not a runtime grant.
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::portable_business::{
    authoring::{inspect, Field, HostInputs, Status},
    check_bindings, execute,
    host::{Aborted, Run, Terminal},
    BindingIssue, CheckError, Context, Outcome, Refusal, Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, time::Duration};

const DOCUMENT: &str = "synthetic_private_document";
const NODE: &str = "synthetic_private_action";
const CAUSE: &str = "private_host_cause";
const DETAIL: &str = "private_host_detail";
const CODE: &str = " Hoá đơn khác kỳ ";
const MESSAGE: &str = "SYNTHETIC_PRIVATE_MESSAGE";
type Inputs = HashMap<Id, Input>;

fn id(id: &str) -> Id {
    Id::new(id).unwrap()
}

fn text(s: &str) -> Input {
    Input::Text(s.into())
}

fn var(s: &str) -> Input {
    Input::Variable(id(s))
}

fn author() -> WorkflowDraft {
    let variables = [CAUSE, DETAIL].map(|key| Variable {
        id: id(key),
        name: format!("Synthetic {key}"),
        ty: Scalar::Text,
        scope: Scope::Input,
    });
    let doc = WorkflowDocument::with_variables(id(DOCUMENT), 1, vec![], variables.into()).unwrap();
    let mut draft = WorkflowDraft::new("Synthetic business review", EditorSession::new(doc));
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id(DOCUMENT),
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id(NODE),
            action: Action::catalog(
                "queue.raise_business",
                1,
                Bindings {
                    inputs: [("code".into(), var(CAUSE)), ("message".into(), var(DETAIL))].into(),
                    ..Default::default()
                },
            )
            .unwrap(),
        })
        .unwrap();
    draft
}

fn pin<'a>(wire: &'a [u8], inputs: &'a Inputs, control: &'a WaitControl) -> Request<'a> {
    Request {
        workflow: wire,
        revision_hash: Sha256::digest(wire).into(),
        inputs,
        control,
        deadline: Deadline::after(Duration::from_secs(3)).unwrap(),
    }
}

fn refusal(reason: Refusal, issue: Option<BindingIssue>) -> Result<(), CheckError> {
    Err(CheckError { reason, issue })
}

#[test]
fn selected_saved_dual_and_shared_bindings_use_exact_host_slots() {
    let mut draft = author();
    let temp = tempfile::tempdir().unwrap();
    let separate_path = temp.path().join("separate.lwflow");
    draft.save_as(&separate_path).unwrap();
    let separate = fs::read(&separate_path).unwrap();

    draft
        .dispatch(Command::SetBinding {
            workflow: id(DOCUMENT),
            revision: draft.editor().document().revision(),
            node_id: id(NODE),
            binding: Binding::Field {
                action: "queue.raise_business".into(),
                version: 1,
                change: Change::Input {
                    key: "message".into(),
                    value: Some(var(CAUSE)),
                },
            },
        })
        .unwrap();
    let shared_path = temp.path().join("shared.lwflow");
    draft.save_as(&shared_path).unwrap();
    let shared = fs::read(&shared_path).unwrap();
    assert_ne!(separate, shared);
    for (path, wire) in [(&separate_path, &separate), (&shared_path, &shared)] {
        let OpenedWorkflow::Editable(reopened) = open(path).unwrap() else {
            panic!("synthetic file must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), *wire);
    }

    let ctl = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let one = Inputs::from([(id(CAUSE), text(CODE))]);
    let two = Inputs::from([(id(CAUSE), text(CODE)), (id(DETAIL), text(""))]);
    let check = |wire, inputs| check_bindings(pin(wire, inputs, &ctl), Context::Isolated, &veto);
    assert_eq!(check(&separate, &two), Ok(())); // Explicit empty optional Text accepted.
    assert_eq!(check(&shared, &one), Ok(()));
    for (wire, inputs) in [(&separate, &one), (&shared, &two)] {
        assert_eq!(
            check(wire, inputs),
            refusal(
                Refusal::InvalidBinding,
                Some(BindingIssue::InputCountMismatch)
            )
        );
        assert_eq!(
            execute(pin(wire, inputs, &ctl), Context::Isolated),
            Outcome::Refused(Refusal::InvalidBinding)
        );
    }
    // The newly edited revision cannot be diagnosed with the previous pin.
    let mut stale = pin(&shared, &one, &ctl);
    stale.revision_hash = Sha256::digest(&separate).into();
    assert_eq!(
        check_bindings(stale, Context::Isolated, &veto),
        refusal(Refusal::StaleRevision, None)
    );
    assert_eq!(fs::read(shared_path).unwrap(), shared);
}

#[test]
fn first_bound_field_issue_matches_execution_and_never_exposes_private_data() {
    let draft = author();
    let wire = draft.to_bytes().unwrap();
    let ctl = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let long = "đ".repeat(4097);
    let controls = [
        (
            Inputs::from([
                (id(CAUSE), text(CODE)),
                (id("wrong_private_key"), text(MESSAGE)),
            ]),
            Refusal::InvalidBinding,
            BindingIssue::MissingHostInput(Field::Message),
        ),
        (
            Inputs::from([
                (id(CAUSE), Input::Boolean(false)),
                (id(DETAIL), text(&long)),
            ]),
            Refusal::InvalidBinding,
            BindingIssue::NotText(Field::Code),
        ),
        (
            Inputs::from([(id(CAUSE), text(" \u{3000}")), (id(DETAIL), text(&long))]),
            Refusal::TooLarge,
            BindingIssue::TooLarge(Field::Message),
        ),
    ];
    for (map, reason, issue) in controls {
        let err = check_bindings(pin(&wire, &map, &ctl), Context::Isolated, &veto).unwrap_err();
        assert_eq!(err.issue, Some(issue));
        assert_eq!(err.reason, reason);
        let debug = format!("{err:?}");
        for private in [
            CAUSE,
            DETAIL,
            DOCUMENT,
            NODE,
            CODE,
            MESSAGE,
            "wrong_private_key",
        ] {
            assert!(!debug.contains(private), "private fixture contents escaped");
        }
        assert_eq!(
            execute(pin(&wire, &map, &ctl), Context::Isolated),
            Outcome::Refused(reason)
        );
        assert!(
            Run::from_editor(&draft, pin(&wire, &map, &ctl), Context::Isolated, &veto).is_err()
        );
    }
}

#[test]
fn refused_identity_shape_controls_or_wire_provide_no_field_details() {
    let draft = author();
    let wire = draft.to_bytes().unwrap();
    let wrong = Inputs::from([(id(CAUSE), text(CODE)), (id(DETAIL), Input::Boolean(false))]);
    let ctl_signal = StopSignal::default();
    let ctl = ctl_signal.control();
    let veto = StopSignal::default().control();
    let empty = WorkflowDraft::new(
        "Synthetic empty design",
        EditorSession::new(
            WorkflowDocument::with_variables(id(DOCUMENT), 1, vec![], vec![]).unwrap(),
        ),
    )
    .to_bytes()
    .unwrap();
    for (bytes, context, reason) in [
        (&wire[..], Context::Unresolved, Refusal::UnverifiedEffects),
        (&empty[..], Context::Isolated, Refusal::Unsupported),
        (&b"{"[..], Context::Isolated, Refusal::InvalidBinding),
    ] {
        assert_eq!(
            check_bindings(pin(bytes, &wrong, &ctl), context, &veto),
            refusal(reason, None)
        );
    }
    let mut expired = pin(&wire, &wrong, &ctl);
    expired.deadline = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    veto.cancel();
    assert_eq!(
        check_bindings(expired, Context::Isolated, &veto),
        refusal(Refusal::Wait(WaitError::TimedOut), None)
    );
    assert_eq!(
        check_bindings(pin(&wire, &wrong, &ctl), Context::Isolated, &veto),
        refusal(Refusal::Wait(WaitError::Cancelled), None)
    );
    ctl_signal.stop();
    assert_eq!(
        check_bindings(pin(&wire, &wrong, &ctl), Context::Isolated, &veto),
        refusal(Refusal::Wait(WaitError::Stopped), None)
    );
}

#[test]
fn successful_private_advisory_cannot_release_or_bypass_the_original_veto() {
    use std::io::Read;

    let mut editor = author();
    let temp = tempfile::tempdir().unwrap();
    let selected_path = temp.path().join("selected-business.lwflow");
    editor.save_as(&selected_path).unwrap();
    let selected = editor.to_bytes().unwrap(); // Independent of frame reads below.
    let revision_hash = Sha256::digest(&selected).into();
    let OpenedWorkflow::Editable(reopened) = open(&selected_path).unwrap() else {
        panic!("the selected editor fixture must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), selected);
    let status = Ok(Status::NeedsHostInputs(HostInputs::SeparateCodeAndMessage));
    assert_eq!(inspect(&reopened), status);
    let inputs = Inputs::from([(id(CAUSE), text(CODE)), (id(DETAIL), text(MESSAGE))]);

    enum VetoAt {
        BeforeAdmission,
        BeforeRelease,
        AfterRelease,
    }

    // Each row is a distinct synthetic fixture, with exactly one admission
    // attempt at most. Neither an editor status nor an advisory is a permit.
    for cut in [
        VetoAt::BeforeAdmission,
        VetoAt::BeforeRelease,
        VetoAt::AfterRelease,
    ] {
        let control = StopSignal::default().control();
        let revoke = StopSignal::default();
        let veto = revoke.control();
        let deadline = Deadline::after(Duration::from_secs(3)).unwrap();
        let request = || Request {
            workflow: &selected,
            revision_hash,
            inputs: &inputs,
            control: &control,
            deadline,
        };
        assert_eq!(check_bindings(request(), Context::Isolated, &veto), Ok(()));
        if matches!(cut, VetoAt::BeforeAdmission) {
            revoke.stop();
            match Run::from_editor(&reopened, request(), Context::Isolated, &veto) {
                Err(Aborted) => (),
                Ok(_) => panic!("a prior advisory cannot admit a vetoed request"),
            }
            assert_eq!(control.check(), Ok(()));
            assert_eq!(
                check_bindings(request(), Context::Isolated, &veto),
                refusal(Refusal::Wait(WaitError::Stopped), None)
            );
            continue;
        }

        let run = Run::from_editor(&reopened, request(), Context::Isolated, &veto).unwrap();
        let mut received = Vec::new();
        fs::File::open(&selected_path)
            .unwrap()
            .read_to_end(&mut received)
            .unwrap();
        assert_eq!(received, selected);
        let staged = run.feed(&received).unwrap().prepare_terminal_at_eof();
        assert_eq!(veto.check(), Ok(()));
        if matches!(cut, VetoAt::BeforeRelease) {
            revoke.stop();
            let terminal = staged.release();
            assert_eq!(terminal, Terminal::Aborted);
            assert_eq!(format!("{terminal:?}"), "Aborted");
        } else {
            let terminal = staged.release();
            assert_eq!(terminal, Terminal::BusinessFailed);
            revoke.stop();
            assert_eq!(format!("{terminal:?}"), "BusinessFailed");
        }
        assert_eq!(control.check(), Ok(()));
        assert_eq!(inspect(&reopened), status);
    }
}
