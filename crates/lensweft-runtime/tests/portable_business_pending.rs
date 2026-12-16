//! Actual Linux WouldBlock is not EOF, even after the entire approved frame.
#![cfg(target_os = "linux")]

use lensweft_editor::{
    workflow::WorkflowDraft, Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::portable_business::{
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
    thread,
    time::{Duration, Instant},
};

struct Fixture {
    draft: WorkflowDraft,
    bytes: Vec<u8>,
    args: HashMap<Id, Input>,
}

fn id(v: &str) -> Id {
    Id::new(v).unwrap()
}

impl Fixture {
    fn new() -> Self {
        let workflow = id("synthetic-document");
        let key = id("synthetic-cause");
        let document = WorkflowDocument::with_variables(
            workflow.clone(),
            1,
            vec![],
            vec![Variable {
                id: key.clone(),
                name: "Synthetic cause".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            }],
        )
        .unwrap();
        let mut draft = WorkflowDraft::new(
            "Synthetic open-source Business",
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
                node_id: id("synthetic-action"),
                action: Action::catalog(
                    "queue.raise_business",
                    1,
                    Bindings {
                        inputs: [("code".into(), Input::Variable(key.clone()))].into(),
                        ..Default::default()
                    },
                )
                .unwrap(),
            })
            .unwrap();
        let bytes = draft.to_bytes().unwrap();
        assert!((2..4096).contains(&bytes.len()));
        Self {
            draft,
            bytes,
            args: [(key, Input::Text("Hoá đơn khác kỳ".into()))].into(),
        }
    }

    fn admit<'a>(
        &'a self,
        control: &'a WaitControl,
        veto: &'a WaitControl,
        deadline: Deadline,
    ) -> Run<'a> {
        Run::from_editor(
            &self.draft,
            Request {
                workflow: &self.bytes,
                revision_hash: Sha256::digest(&self.bytes).into(),
                inputs: &self.args,
                control,
                deadline,
            },
            Context::Isolated,
            veto,
        )
        .unwrap()
    }
}

fn socketpair() -> (UnixStream, UnixStream) {
    let (rx, tx) = UnixStream::pair().unwrap();
    rx.set_nonblocking(true).unwrap();
    tx.set_nonblocking(true).unwrap();
    (rx, tx)
}

fn assert_pending_source(rx: &mut UnixStream) {
    assert_eq!(
        rx.read(&mut [0_u8; 17]).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
}

fn drain_ready<'a>(mut run: Run<'a>, rx: &mut UnixStream) -> (Run<'a>, usize) {
    let mut n = 0;
    let mut block = [0_u8; 17];
    loop {
        match rx.read(&mut block) {
            Ok(0) => panic!("peer is open, so EOF must not be observed"),
            Ok(len) => {
                run = run.feed(&block[..len]).unwrap();
                n += len;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return (run, n),
            Err(_) => panic!("unexpected synthetic source failure"),
        }
    }
}

#[test]
fn open_peer_stays_pending_before_partial_and_after_complete_frame_until_real_eof() {
    let fixture = Fixture::new();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let uncapped = Deadline::after(Duration::from_secs(75)).unwrap();
    let (mut rx, mut tx) = socketpair();
    let before = Instant::now();
    let run = fixture.admit(&control, &veto, uncapped);
    let after = Instant::now();

    assert_pending_source(&mut rx);
    let (run, bounded) = run.continue_pending().unwrap();
    assert!(bounded.expires_at() >= before + Duration::from_secs(30));
    assert!(bounded.expires_at() <= after + Duration::from_secs(30));
    assert!(bounded.expires_at() < uncapped.expires_at());

    let half = fixture.bytes.len() / 2;
    tx.write_all(&fixture.bytes[..half]).unwrap();
    let (run, first) = drain_ready(run, &mut rx);
    assert_eq!(first, half);
    let (run, still) = run.continue_pending().unwrap();
    assert_eq!(still, bounded);

    tx.write_all(&fixture.bytes[half..]).unwrap();
    let (run, second) = drain_ready(run, &mut rx);
    assert_eq!(first + second, fixture.bytes.len());
    let (run, still) = run.continue_pending().unwrap();
    assert_eq!(still, bounded); // The complete approved frame is still not EOF.
    assert_pending_source(&mut rx);

    tx.shutdown(Shutdown::Write).unwrap();
    assert_eq!(rx.read(&mut [0_u8; 17]).unwrap(), 0);
    assert_eq!(run.finish(), Terminal::BusinessFailed);
}

#[test]
fn late_independent_revocation_at_would_block_consumes_complete_run_without_a_failure_signal() {
    let fixture = Fixture::new();
    let control = StopSignal::default().control();
    let veto = StopSignal::default().control();
    let original = Deadline::after(Duration::from_secs(4)).unwrap();
    let (mut rx, mut tx) = socketpair();
    let run = fixture.admit(&control, &veto, original);
    tx.write_all(&fixture.bytes).unwrap();
    let (run, total) = drain_ready(run, &mut rx);
    assert_eq!(total, fixture.bytes.len());

    let (run, waiting_deadline) = run.continue_pending().unwrap();
    assert_eq!(waiting_deadline, original);
    veto.cancel();
    assert!(control.check().is_ok());
    assert_pending_source(&mut rx);
    assert!(matches!(run.continue_pending(), Err(Aborted)));

    // EOF can later arrive on the source, but the consumed run cannot finish.
    tx.shutdown(Shutdown::Write).unwrap();
    assert_eq!(rx.read(&mut [0_u8; 17]).unwrap(), 0);
}

#[test]
fn pending_never_rearms_original_cancel_stop_or_expiry() {
    let fixture = Fixture::new();
    for kind in ["cancel", "stop", "expire"] {
        let stop = StopSignal::default();
        let control = stop.control();
        let veto = StopSignal::default().control();
        let original = Deadline::after(if kind == "expire" {
            Duration::from_millis(350)
        } else {
            Duration::from_secs(4)
        })
        .unwrap();
        let (mut rx, mut tx) = socketpair();
        let run = fixture.admit(&control, &veto, original);
        assert_pending_source(&mut rx);
        let (run, returned) = run.continue_pending().unwrap();
        assert_eq!(returned, original);
        match kind {
            "cancel" => control.cancel(),
            "stop" => stop.stop(),
            "expire" => thread::sleep(original.remaining() + Duration::from_millis(2)),
            _ => unreachable!(),
        }
        assert_pending_source(&mut rx);
        assert!(matches!(run.continue_pending(), Err(Aborted)), "{kind}");
        assert_eq!(tx.write(&[1]).unwrap(), 1); // The peer was still open.
    }
}
