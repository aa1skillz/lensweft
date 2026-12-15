//! Private C15 + Wave U03 coexistence proof only: readiness, EOF, release.
#![cfg(target_os = "linux")]

use lensweft_editor::{
    workflow::WorkflowDraft, Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot,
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
    io::{ErrorKind, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    time::Duration,
};

struct Selected {
    draft: WorkflowDraft,
    wire: Vec<u8>,
    inputs: HashMap<Id, Input>,
}

impl Selected {
    fn new() -> Self {
        let workflow = Id::new("synthetic-workflow").unwrap();
        let document =
            WorkflowDocument::with_variables(workflow.clone(), 1, vec![], vec![]).unwrap();
        let mut draft = WorkflowDraft::new(
            "Synthetic Business readiness/release",
            EditorSession::new(document),
        );
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow,
                    revision: 1,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: Id::new("synthetic-action").unwrap(),
                action: Action::catalog(
                    "queue.raise_business",
                    1,
                    Bindings {
                        inputs: [("code".into(), Input::Text("Hoá đơn khác kỳ".into()))].into(),
                        ..Default::default()
                    },
                )
                .unwrap(),
            })
            .unwrap();
        let wire = draft.to_bytes().unwrap();
        assert!((2..4096).contains(&wire.len()));
        Self {
            draft,
            wire,
            inputs: HashMap::new(),
        }
    }

    fn admit<'a>(
        &'a self,
        control: &'a WaitControl,
        veto: &'a WaitControl,
        original: Deadline,
    ) -> Run<'a> {
        let checked = check_bindings_for_handoff(
            Request {
                workflow: &self.wire,
                revision_hash: Sha256::digest(&self.wire).into(),
                inputs: &self.inputs,
                control,
                deadline: original,
            },
            Context::Isolated,
            veto,
        )
        .unwrap();
        let (request, same_veto) = checked.into_request().unwrap();
        assert_eq!(request.deadline, original);
        assert!(std::ptr::eq(same_veto, veto));
        Run::from_editor(&self.draft, request, Context::Isolated, same_veto).unwrap()
    }
}

fn queue_frame(wire: &[u8]) -> (UnixStream, UnixStream) {
    let (rx, mut tx) = UnixStream::pair().unwrap();
    rx.set_nonblocking(true).unwrap();
    tx.set_nonblocking(true).unwrap();
    tx.write_all(wire).unwrap();
    (rx, tx)
}

fn until_waiting<'a>(
    mut run: Run<'a>,
    rx: &mut UnixStream,
    expected: usize,
) -> (Run<'a>, Deadline) {
    let mut buf = [0_u8; 17];
    let mut read = 0;
    loop {
        match rx.read(&mut buf) {
            Ok(0) => panic!("open fixture peer must not signal EOF"),
            Ok(n) => {
                run = run.feed(&buf[..n]).unwrap();
                read += n;
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                assert_eq!(read, expected);
                return run.continue_pending().unwrap();
            }
            Err(_) => panic!("unexpected fixture source failure"),
        }
    }
}

#[test]
fn real_eof_after_pending_releases_only_under_the_same_retained_veto() {
    let selected = Selected::new();
    for revoked_after_prepare in [false, true] {
        let control = StopSignal::default().control();
        let veto = StopSignal::default().control();
        let original = Deadline::after(Duration::from_secs(4)).unwrap();
        let (mut rx, tx) = queue_frame(&selected.wire);
        let run = selected.admit(&control, &veto, original);
        let (waiting, deadline) = until_waiting(run, &mut rx, selected.wire.len());
        assert_eq!(deadline, original); // All approved bytes, but still no EOF.

        tx.shutdown(Shutdown::Write).unwrap();
        assert_eq!(rx.read(&mut [0_u8; 1]).unwrap(), 0);
        let prepared = waiting.prepare_terminal_at_eof();
        assert!(control.check().is_ok());
        if revoked_after_prepare {
            veto.cancel(); // After evaluation, before any terminal is returned.
        }
        assert_eq!(
            prepared.release(),
            if revoked_after_prepare {
                Terminal::Aborted
            } else {
                Terminal::BusinessFailed
            }
        );
    }
}

#[test]
fn trailing_byte_after_pending_refuses_before_terminal_preparation() {
    let selected = Selected::new();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let original = Deadline::after(Duration::from_secs(4)).unwrap();
    let (mut rx, mut tx) = queue_frame(&selected.wire);
    let run = selected.admit(&control, &veto, original);
    let (waiting, deadline) = until_waiting(run, &mut rx, selected.wire.len());
    assert_eq!(deadline, original);

    tx.write_all(b"x").unwrap();
    let mut extra = [0_u8; 1];
    assert_eq!(rx.read(&mut extra).unwrap(), 1);
    assert!(matches!(waiting.feed(&extra), Err(Aborted)));
    tx.shutdown(Shutdown::Write).unwrap();
    assert_eq!(rx.read(&mut extra).unwrap(), 0); // Consumed run cannot prepare.
}
