//! Public library boundary tests for the existing isolated approval contract.
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Orientation, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::portable_business::{
    host::{Aborted, Run, Terminal},
    Context, Request,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io::Read, time::Duration};

const CODE: &str = "Hoá đơn không khớp";
const NOTE: &str = "SYNTHETIC_PRIVATE_CANARY";
type Inputs = HashMap<Id, Input>;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn author(code: Input, message: Option<Input>) -> WorkflowDraft {
    let variables = ["code", "detail"].map(|key| Variable {
        id: id(key),
        name: key.into(),
        ty: Scalar::Text,
        scope: Scope::Input,
    });
    let document =
        WorkflowDocument::with_variables(id("invoice"), 20, vec![], variables.into()).unwrap();
    let mut editor = WorkflowDraft::new("Synthetic invoice review", EditorSession::new(document));
    let mut bindings = Bindings::default();
    bindings.inputs.insert("code".into(), code);
    if let Some(message) = message {
        bindings.inputs.insert("message".into(), message);
    }
    editor
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("invoice"),
                revision: 20,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("mismatch"),
            action: Action::catalog("queue.raise_business", 1, bindings).unwrap(),
        })
        .unwrap();
    editor
}

fn budget() -> Deadline {
    Deadline::after(Duration::from_secs(4)).unwrap()
}

// This fixture helper stands for the trusted host's separate approval step.
// It is invoked on editor-owned bytes before any read-source bytes cross.
fn approve<'a>(
    editor_bytes: &'a [u8],
    inputs: &'a Inputs,
    control: &'a WaitControl,
    deadline: Deadline,
) -> Request<'a> {
    Request {
        workflow: editor_bytes,
        revision_hash: Sha256::digest(editor_bytes).into(),
        inputs,
        control,
        deadline,
    }
}

fn from_disk(mut run: Run<'_>, mut source: impl Read) -> Terminal {
    let mut chunk = [0; 13];
    loop {
        match source.read(&mut chunk) {
            Ok(0) => return run.finish(),
            Ok(n) => match run.feed(&chunk[..n]) {
                Ok(next) => run = next,
                Err(Aborted) => return Terminal::Aborted,
            },
            Err(_) => return Terminal::Aborted,
        }
    }
}

#[test]
fn editor_save_reopen_to_one_masked_terminal_with_two_typed_shapes() {
    for (code, message, inputs) in [
        (
            Input::Variable(id("code")),
            Some(Input::Variable(id("detail"))),
            Inputs::from([
                (id("code"), Input::Text(CODE.into())),
                (id("detail"), Input::Text(NOTE.into())),
            ]),
        ),
        (Input::Text(CODE.into()), None, Inputs::new()),
    ] {
        let mut source = author(code, message);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("invoice.lwflow");
        source.save_as(&path).unwrap();
        let selected = source.to_bytes().unwrap();
        let OpenedWorkflow::Editable(opened) = open(&path).unwrap() else {
            panic!()
        };
        assert_eq!(opened.editor().document(), source.editor().document());
        let control = StopSignal::default().control();
        let veto = StopSignal::default().control();
        let run = Run::from_editor(
            &opened,
            approve(&selected, &inputs, &control, budget()),
            Context::Isolated,
            &veto,
        )
        .unwrap();
        let terminal = from_disk(run, fs::File::open(&path).unwrap());
        assert_eq!(terminal, Terminal::BusinessFailed);
        assert_eq!(format!("{terminal:?}"), "BusinessFailed");
        assert_eq!(fs::read(path).unwrap(), selected);
    }
}

#[test]
fn exact_saved_approval_cannot_drift_at_same_revision_or_after_undo() {
    let mut editor = author(Input::Text(CODE.into()), None);
    let mut rotated = author(Input::Text(CODE.into()), None);
    let selected = editor.to_bytes().unwrap();
    let revision = editor.editor().document().revision();
    let original_body = editor.editor().document().body().to_vec();
    let args = Inputs::new();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let accepts = |candidate: &WorkflowDraft| {
        Run::from_editor(
            candidate,
            approve(&selected, &args, &control, budget()),
            Context::Isolated,
            &veto,
        )
        .is_ok()
    };
    assert!(accepts(&editor));
    rotated
        .dispatch(Command::SetOrientation(Orientation::Horizontal))
        .unwrap();
    assert_eq!(rotated.editor().document().revision(), revision);
    assert!(!accepts(&rotated));
    editor
        .dispatch(Command::DeleteAction {
            workflow: id("invoice"),
            revision,
            scope: vec![],
            node_id: id("mismatch"),
        })
        .unwrap();
    assert!(!accepts(&editor));
    editor.dispatch(Command::Undo).unwrap();
    assert_eq!(editor.editor().document().body(), original_body);
    assert!(!accepts(&editor));
}

#[test]
fn no_pin_override_or_authority_from_body_and_no_late_success() {
    let draft = author(Input::Variable(id("code")), None);
    let approved = draft.to_bytes().unwrap();
    let inputs = Inputs::from([(id("code"), Input::Text(CODE.into()))]);
    let control = StopSignal::default().control();
    let stop = StopSignal::default();
    let veto = stop.control();
    let start = || approve(&approved, &inputs, &control, budget());
    assert!(matches!(
        Run::from_editor(&draft, start(), Context::Unknown, &veto),
        Err(Aborted)
    ));
    assert!(matches!(
        Run::from_editor(&draft, start(), Context::Unresolved, &veto),
        Err(Aborted)
    ));
    let mut wrong = start();
    wrong.revision_hash[0] ^= 1;
    assert!(matches!(
        Run::from_editor(&draft, wrong, Context::Isolated, &veto),
        Err(Aborted)
    ));
    let mut tampered = approved.clone();
    tampered[..NOTE.len()].copy_from_slice(NOTE.as_bytes());
    let proof = Run::from_editor(
        &draft,
        approve(&tampered, &inputs, &control, budget()),
        Context::Isolated,
        &veto,
    );
    assert!(matches!(proof, Err(Aborted)));
    let isolated = || Run::from_editor(&draft, start(), Context::Isolated, &veto).unwrap();
    assert!(matches!(isolated().feed(&[]), Err(Aborted)));
    assert!(matches!(
        isolated().feed(&approved).unwrap().feed(b" "),
        Err(Aborted)
    ));
    let edited = isolated().feed(&tampered).unwrap().finish();
    assert_eq!(edited, Terminal::Aborted);
    assert_eq!(format!("{edited:?}"), "Aborted");
    assert_eq!(
        isolated()
            .feed(&approved[..approved.len() - 1])
            .unwrap()
            .finish(),
        Terminal::Aborted
    );
    let wrong_type = Inputs::from([(id("code"), Input::Boolean(true))]);
    assert!(matches!(
        Run::from_editor(
            &draft,
            approve(&approved, &wrong_type, &control, budget()),
            Context::Isolated,
            &veto,
        ),
        Err(Aborted)
    ));
    let full = isolated().feed(&approved).unwrap();
    let partial = isolated().feed(&approved[..1]).unwrap();
    stop.stop();
    assert_eq!(control.check(), Ok(()));
    assert!(matches!(partial.feed(&approved[1..]), Err(Aborted)));
    assert_eq!(full.finish(), Terminal::Aborted);
}

#[test]
fn original_deadline_cancel_and_stop_are_not_replaced_at_eof() {
    let draft = author(Input::Text(CODE.into()), None);
    let bytes = draft.to_bytes().unwrap();
    let args = Inputs::new();
    let stop = StopSignal::default();
    let control = stop.control();
    let veto = StopSignal::default().control();
    let choose = |c, deadline| {
        Run::from_editor(
            &draft,
            approve(&bytes, &args, c, deadline),
            Context::Isolated,
            &veto,
        )
        .unwrap()
    };
    let deadline = Deadline::after(Duration::from_millis(500)).unwrap();
    let late = choose(&control, deadline).feed(&bytes).unwrap();
    std::thread::sleep(deadline.remaining());
    assert_eq!(late.finish(), Terminal::Aborted);
    let cancelled = choose(&control, budget()).feed(&bytes).unwrap();
    control.cancel();
    assert_eq!(cancelled.finish(), Terminal::Aborted);
    let next = stop.control();
    let stopped = choose(&next, budget()).feed(&bytes).unwrap();
    stop.stop();
    assert_eq!(stopped.finish(), Terminal::Aborted);
}

#[test]
fn rejects_bad_typed_bindings_before_accepting_a_frame() {
    let draft = author(
        Input::Variable(id("code")),
        Some(Input::Variable(id("detail"))),
    );
    let bytes = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let good =
        |code: Input, detail: Input| Inputs::from([(id("code"), code), (id("detail"), detail)]);
    let text = |s: &str| Input::Text(s.into());
    let rejected = [
        Inputs::from([(id("code"), text(CODE))]),
        Inputs::from([(id("code"), text(CODE)), (id("unrelated"), text(NOTE))]),
        good(Input::Boolean(true), text(NOTE)),
        good(text(" \u{3000}"), text(NOTE)),
        good(text(&"đ".repeat(4097)), text(NOTE)),
        good(text(CODE), text(&"đ".repeat(4097))),
    ];
    for supplied in &rejected {
        match Run::from_editor(
            &draft,
            approve(&bytes, supplied, &control, budget()),
            Context::Isolated,
            &veto,
        ) {
            Err(refusal) => assert_eq!(format!("{refusal:?}"), "Aborted"),
            Ok(_) => panic!("invalid request entered frame intake"),
        }
    }
    let maximum = good(text(&"đ".repeat(4096)), text(""));
    let selected = Run::from_editor(
        &draft,
        approve(&bytes, &maximum, &control, budget()),
        Context::Isolated,
        &veto,
    )
    .unwrap();
    assert_eq!(
        selected.feed(&bytes).unwrap().finish(),
        Terminal::BusinessFailed
    );
}

#[test]
fn a_fresh_matching_pin_does_not_admit_multiple_steps() {
    let mut draft = author(Input::Text(CODE.into()), None);
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("invoice"),
                revision: 21,
                scope: vec![],
                left: Some(id("mismatch")),
                right: None,
            },
            node_id: id("must_not_run"),
            action: Action::Log {
                message: NOTE.into(),
            },
        })
        .unwrap();
    let bytes = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let inputs = Inputs::new();
    assert!(matches!(
        Run::from_editor(
            &draft,
            approve(&bytes, &inputs, &control, budget()),
            Context::Isolated,
            &veto
        ),
        Err(Aborted)
    ));
}

#[test]
fn fragmented_wire_keeps_mismatch_private_until_eof() {
    let mut draft = author(Input::Text(CODE.into()), Some(Input::Text(NOTE.into())));
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("fragmented.lwflow");
    draft.save_as(&path).unwrap();
    let pinned = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!()
    };
    let submitted = fs::read(path).unwrap();
    assert_eq!(pinned, submitted);
    let inputs = Inputs::new();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let finish = |wire: &[u8], chunk_size: usize| {
        let mut state = Run::from_editor(
            &reopened,
            approve(&pinned, &inputs, &control, budget()),
            Context::Isolated,
            &veto,
        )
        .unwrap();
        for chunk in wire.chunks(chunk_size) {
            // Shapes and controls are the same, so feed cannot reveal an
            // incorrect prefix or the position of a changed byte.
            state = state.feed(chunk).expect("frame shape is unchanged");
        }
        state.finish()
    };
    let corruptions = [
        vec![0],
        vec![submitted.len() / 2],
        vec![submitted.len() - 1],
        vec![0, submitted.len() - 1], // an aggregate XOR alone would cancel
    ];
    for (chunk_size, changes) in [1, 19, 64, 113].into_iter().zip(corruptions) {
        assert_eq!(finish(&submitted, chunk_size), Terminal::BusinessFailed);
        let mut different = submitted.clone();
        for i in changes {
            different[i] ^= 0x01;
        }
        let terminal = finish(&different, chunk_size);
        assert_eq!(terminal, Terminal::Aborted);
        assert_eq!(format!("{terminal:?}"), "Aborted");
    }
}

#[test]
fn multi_block_equality_does_not_make_full_input_commit_or_ignore_veto() {
    // Escape-heavy Text within each 8 KiB field limit yields >32 KiB encoded
    // wire without creating a new fixture type or weakening either limit.
    let draft = author(
        Input::Text("\"".repeat(8192)),
        Some(Input::Text("\\".repeat(8192))),
    );
    let selected = draft.to_bytes().unwrap();
    assert!(selected.len() > 32768);
    let args = Inputs::new();
    let control = StopSignal::default().control();
    let revoke = StopSignal::default();
    let veto = revoke.control();
    let start = || {
        Run::from_editor(
            &draft,
            approve(&selected, &args, &control, budget()),
            Context::Isolated,
            &veto,
        )
        .unwrap()
    };
    assert_eq!(
        start().feed(&selected).unwrap().finish(),
        Terminal::BusinessFailed
    );
    let partial = start().feed(&selected[..16400]).unwrap();
    let full = start().feed(&selected).unwrap();
    revoke.stop();
    assert_eq!(control.check(), Ok(()));
    assert!(matches!(partial.feed(&selected[16400..]), Err(Aborted)));
    assert_eq!(full.finish(), Terminal::Aborted);
}

#[test]
fn evaluated_terminal_remains_unreleased_until_the_original_gate() {
    let mut editor = author(
        Input::Variable(id("code")),
        Some(Input::Variable(id("detail"))),
    );
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("release-boundary.lwflow");
    editor.save_as(&path).unwrap();
    let pinned = editor.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
        panic!("exact editor file must reopen");
    };
    let received = fs::read(&path).unwrap(); // Existing File read through EOF.
    assert_eq!(received, pinned);
    let inputs = Inputs::from([
        (id("code"), Input::Text(CODE.into())),
        (id("detail"), Input::Text(NOTE.into())),
    ]);

    #[derive(Clone, Copy)]
    enum Gate {
        Clear,
        Stop,
        Cancel,
        Veto,
        Elapsed,
    }

    for gate in [
        Gate::Clear,
        Gate::Stop,
        Gate::Cancel,
        Gate::Veto,
        Gate::Elapsed,
    ] {
        let stop = StopSignal::default();
        let control = stop.control();
        let revoke = StopSignal::default();
        let veto = revoke.control();
        let deadline = match gate {
            Gate::Elapsed => Deadline::after(Duration::from_millis(750)).unwrap(),
            _ => budget(),
        };
        let run = Run::from_editor(
            &reopened,
            approve(&pinned, &inputs, &control, deadline),
            Context::Isolated,
            &veto,
        )
        .unwrap();
        let prepared = run.feed(&received).unwrap().prepare_terminal_at_eof();
        assert_eq!(control.check(), Ok(()));
        assert_eq!(veto.check(), Ok(()));
        assert!(!deadline.remaining().is_zero());

        match gate {
            Gate::Clear => {
                let returned = prepared.release();
                assert_eq!(returned, Terminal::BusinessFailed);
                assert_eq!(format!("{returned:?}"), "BusinessFailed");
                revoke.stop();
                assert_eq!(returned, Terminal::BusinessFailed);
            }
            gate => {
                match gate {
                    Gate::Stop => stop.stop(),
                    Gate::Cancel => control.cancel(),
                    Gate::Veto => revoke.stop(),
                    Gate::Elapsed => {
                        // Only measure the original cutoff after evaluation.
                        std::thread::sleep(deadline.remaining());
                        assert!(deadline.remaining().is_zero());
                    }
                    Gate::Clear => unreachable!(),
                }
                let returned = prepared.release();
                assert_eq!(returned, Terminal::Aborted);
                assert_eq!(format!("{returned:?}"), "Aborted");
            }
        }
    }
}
