//! Runnable lab: genuine one-action leaves. Synthetic inputs only.
//! Output comparisons below are trust-side assertions, not renderer values.
use super::*;
use crate::{
    debugger_observation::{State, ValueAvailability},
    live_observation::{
        Effect, Observation, Presentation, Receiver, StopRequest as Latch,
        Terminal as VisibleTerminal, View, Withheld,
    },
    run_control::{Connection, StopProgress, TerminalKind},
};
use lensweft_wait::WaitError;
use sha2::{Digest, Sha256};
use std::{thread, time::Duration};

const TRIM: &[u8] = include_bytes!("../../examples/text/trim.lwflow");
const REPLACE: &[u8] = include_bytes!("../../examples/text/replace.lwflow");
const NAME: &[u8] = include_bytes!("../../examples/text/sanitize_filename.lwflow");
const NO_REPORT: Observation = Observation {
    stop: Latch::Unobserved,
    terminal: None,
    effect: Effect::Unreported,
};

fn deadline() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn expired() -> Deadline {
    let cutoff = Deadline::after(Duration::from_millis(1)).unwrap();
    thread::sleep(cutoff.remaining());
    assert!(cutoff.remaining().is_zero());
    cutoff
}

fn pin(wire: &[u8]) -> [u8; 32] {
    Sha256::digest(wire).into()
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn prepare(wire: &[u8], inputs: HashMap<Id, Input>) -> Prepared {
    Prepared::new(wire.to_owned(), inputs, pin(wire), deadline()).unwrap()
}

fn current(receiver: &mut Receiver, session: &Session, mode: Presentation) -> View {
    let binding = receiver.bind(session.source(), mode);
    if let Some(packet) = session.source().capture(&binding) {
        receiver.deliver(packet);
    }
    receiver.view()
}

#[test]
fn lab_same_pinned_text_invocation_across_studio_floating_and_tray() {
    let (mut session, work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let identity = session.status().unwrap().identity;
    let mut receiver = Receiver::default();
    assert_eq!(
        current(&mut receiver, &session, Presentation::Studio),
        View::Observed(NO_REPORT)
    );
    let studio_binding = receiver.bind(session.source(), Presentation::Studio);
    let delayed = session.source().capture(&studio_binding).unwrap();
    let staged = thread::spawn(move || work.execute()).join().unwrap();
    assert!(session.debugger().is_none());
    assert!(session.owner.result(identity).unwrap().is_none());
    assert_eq!(
        current(&mut receiver, &session, Presentation::Floating),
        View::Observed(NO_REPORT)
    );
    assert!(!receiver.deliver(delayed));
    let terminal = session.finish(staged).unwrap();
    assert_eq!(terminal.kind, TerminalKind::Completed);
    assert_eq!(terminal.evidence, Evidence::Adapter);
    for mode in [Presentation::Tray, Presentation::Studio] {
        assert_eq!(
            current(&mut receiver, &session, mode),
            View::Observed(Observation {
                terminal: Some(VisibleTerminal::Completed),
                ..NO_REPORT
            })
        );
        assert_eq!(session.status().unwrap().identity, identity);
    }
    let snapshot = session.debugger().unwrap();
    assert_eq!(snapshot.state(), &State::TextCompleted);
    assert_eq!(snapshot.value_availability(), ValueAvailability::BoundText);
    assert_eq!(snapshot.history()[0].node(), &id("cleanCode"));
}

#[test]
fn three_frozen_text_leaves_publish_only_their_exact_private_binding() {
    let cases = [
        (TRIM, HashMap::new(), "trimmed", "Đơn/2026/08"),
        (
            REPLACE,
            HashMap::from([(id("trimmed"), Input::Text("Đơn/2026/08".into()))]),
            "code",
            "Đơn-2026-08",
        ),
        (NAME, HashMap::new(), "candidate", "Đơn_2026_08_.csv"),
    ];
    for (wire, arguments, destination, expected) in cases {
        let (mut session, work) = Host::default()
            .begin(prepare(wire, arguments), deadline())
            .unwrap();
        let observed = session.finish(work.execute()).unwrap();
        assert_eq!(observed.kind, TerminalKind::Completed);
        let binding = session.owner.result(session.identity).unwrap().unwrap();
        assert!(binding.value == expected && binding.destination == id(destination));
    }
}

#[test]
fn before_admission_reject_wrong_pin_non_text_and_elapsed_budget() {
    let wrong_pin = Prepared::new(TRIM.to_owned(), HashMap::new(), pin(NAME), deadline());
    assert!(matches!(
        wrong_pin,
        Err(CheckError {
            reason: Error::StaleRevision,
            ..
        })
    ));
    let not_text = Prepared::new(
        REPLACE.to_owned(),
        HashMap::from([(id("trimmed"), Input::FilePath("synthetic.csv".into()))]),
        pin(REPLACE),
        deadline(),
    );
    assert!(matches!(
        not_text,
        Err(CheckError {
            reason: Error::InvalidBinding,
            ..
        })
    ));
    let timed_out = Prepared::new(TRIM.to_owned(), HashMap::new(), pin(TRIM), expired());
    assert!(matches!(
        timed_out,
        Err(CheckError {
            reason: Error::Wait(WaitError::TimedOut),
            ..
        })
    ));

    let original = Deadline::after(Duration::from_secs(1)).unwrap();
    let prepared = Prepared::new(TRIM.to_owned(), HashMap::new(), pin(TRIM), original).unwrap();
    thread::sleep(original.remaining());
    let mut host = Host::default();
    assert!(matches!(
        host.begin(prepared, deadline()),
        Err(Denied::Wait(WaitError::TimedOut))
    ));
    assert!(host.admitted.is_none());
}

#[test]
fn stop_request_acceptance_and_adapter_return_are_three_distinct_points() {
    let (mut session, work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let mut receiver = Receiver::default();
    let token = session.request_stop().unwrap();
    assert_eq!(
        current(&mut receiver, &session, Presentation::Studio),
        View::Observed(Observation {
            stop: Latch::Requested,
            ..NO_REPORT
        })
    );
    session.accept_stop(token).unwrap();
    assert_eq!(
        current(&mut receiver, &session, Presentation::Floating),
        View::Observed(Observation {
            stop: Latch::Accepted,
            ..NO_REPORT
        })
    );
    assert!(session.debugger().is_none());
    assert_eq!(
        session.finish(work.execute()).unwrap().evidence,
        Evidence::Adapter
    );
    assert_eq!(
        current(&mut receiver, &session, Presentation::Tray),
        View::Observed(Observation {
            stop: Latch::Accepted,
            terminal: Some(VisibleTerminal::ObservedStop),
            ..NO_REPORT
        })
    );
    let snapshot = session.debugger().unwrap();
    assert_eq!(
        snapshot.state(),
        &State::TextRefused(Error::Wait(WaitError::Stopped))
    );
    assert_eq!(
        snapshot.value_availability(),
        ValueAvailability::NotProduced
    );
    assert!(snapshot.history().is_empty());
}

#[test]
fn owner_stop_after_real_leaf_withholds_both_value_and_completed_debugger() {
    let (mut session, work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let staged = work.execute();
    assert!(staged.failure.is_none());
    let token = session.request_stop().unwrap();
    session.accept_stop(token).unwrap();
    let terminal = session.finish(staged).unwrap();
    assert_eq!(terminal.evidence, Evidence::OwnerGate);
    let mut receiver = Receiver::default();
    assert_eq!(
        current(&mut receiver, &session, Presentation::Floating),
        View::Observed(Observation {
            stop: Latch::Accepted,
            terminal: Some(VisibleTerminal::PublicationWithheld(Withheld::StopAccepted)),
            ..NO_REPORT
        })
    );
    assert!(session.debugger().is_none());
    assert!(session.owner.result(session.identity).unwrap().is_none());
}

#[test]
fn rejects_old_identical_wire_output_and_stop_token_under_new_session() {
    let (mut older, old_work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let (mut newer, new_work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    assert_ne!(older.identity, newer.identity);
    assert_eq!(older.identity.revision, newer.identity.revision);
    let old_staged = old_work.execute();
    let old_stop = older.request_stop().unwrap();
    assert_eq!(newer.accept_stop(old_stop), Err(Denied::Stale));
    assert_eq!(newer.finish(old_staged), Err(Denied::Stale));
    assert_eq!(newer.status().unwrap().stop, StopProgress::Unrequested);
    assert!(newer.debugger().is_none());
    assert_eq!(
        newer.finish(new_work.execute()).unwrap().kind,
        TerminalKind::Completed
    );
}

#[test]
fn disconnect_withholds_delayed_result_without_claiming_stop() {
    let (mut session, work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let staged = work.execute();
    let mut receiver = Receiver::default();
    let view = receiver.bind(session.source(), Presentation::Studio);
    let delayed = session.source().capture(&view).unwrap();
    session.disconnect().unwrap();
    assert_eq!(session.finish(staged), Err(Denied::Disconnected));
    assert!(!receiver.deliver(delayed));
    assert_eq!(receiver.view(), View::Disconnected);
    let actual = session.status().unwrap();
    assert_eq!(actual.connection, Connection::Disconnected);
    assert_eq!(actual.stop, StopProgress::Unrequested);
    assert_eq!(actual.terminal, None);
    assert!(session.debugger().is_none());
}

#[test]
fn display_expiry_withholds_view_but_cannot_expire_action() {
    let (mut session, work) = Host::default()
        .begin(prepare(TRIM, HashMap::new()), expired())
        .unwrap();
    let mut receiver = Receiver::default();
    assert_eq!(
        current(&mut receiver, &session, Presentation::Studio),
        View::Expired
    );
    let terminal = session.finish(work.execute()).unwrap();
    assert_eq!(terminal.kind, TerminalKind::Completed);
    assert!(session.owner.result(session.identity).unwrap().is_some());
    assert_eq!(receiver.view(), View::Expired);
    assert!(session.debugger().is_none());
}

#[test]
fn an_editor_emitted_snapshot_is_admitted_once_under_one_owner() {
    use lensweft_editor::workflow::{decode, OpenedWorkflow};
    let OpenedWorkflow::Editable(draft) = decode(TRIM).unwrap() else {
        panic!("expected editable trim fixture")
    };
    let selected_wire = draft.to_bytes().unwrap();
    let selected_pin = pin(&selected_wire);
    let mut host = Host::default();
    let (mut run, work) = host
        .begin(prepare(&selected_wire, HashMap::new()), deadline())
        .unwrap();
    assert_eq!(run.status().unwrap().identity.revision, selected_pin);
    let new_request = || prepare(&selected_wire, HashMap::new());
    assert!(matches!(
        host.begin(new_request(), deadline()),
        Err(Denied::Busy)
    ));
    assert_eq!(run.status().unwrap().terminal, None);
    assert_eq!(
        run.finish(work.execute()).unwrap().kind,
        TerminalKind::Completed
    );
    assert!(matches!(
        host.begin(new_request(), deadline()),
        Err(Denied::Terminal)
    ));
    assert_ne!(selected_wire, TRIM);

    let malformed = b"{not-lwflow".to_vec();
    assert!(matches!(
        Prepared::new(
            malformed.clone(),
            HashMap::new(),
            pin(&malformed),
            deadline()
        ),
        Err(CheckError {
            reason: Error::InvalidBinding,
            ..
        })
    ));
    assert!(matches!(
        Prepared::new(selected_wire, HashMap::new(), pin(TRIM), deadline()),
        Err(CheckError {
            reason: Error::StaleRevision,
            ..
        })
    ));
}

#[test]
fn ordinary_leaf_refusal_retains_original_typed_debugger_error() {
    use lensweft_editor::{
        workflow::{decode, OpenedWorkflow},
        Binding, Change, Command,
    };
    let OpenedWorkflow::Editable(mut draft) = decode(NAME).unwrap() else {
        panic!("expected editable filename fixture")
    };
    draft
        .dispatch(Command::SetBinding {
            workflow: id("suggest"),
            revision: 1,
            node_id: id("suggestName"),
            binding: Binding::Field {
                action: "text.sanitize_filename".into(),
                version: 1,
                change: Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text("...".into())),
                },
            },
        })
        .unwrap();
    let wire = draft.to_bytes().unwrap();
    let mut host = Host::default();
    let (mut session, work) = host
        .begin(prepare(&wire, HashMap::new()), deadline())
        .unwrap();
    let terminal = session.finish(work.execute()).unwrap();
    assert_eq!(terminal.kind, TerminalKind::Refused);
    assert_eq!(terminal.evidence, Evidence::Adapter);
    let snapshot = session.debugger().unwrap();
    assert_eq!(snapshot.state(), &State::TextRefused(Error::EmptyFilename));
    assert_eq!(
        snapshot.value_availability(),
        ValueAvailability::NotProduced
    );
    assert!(session.owner.result(session.identity).unwrap().is_none());
}

mod downstream {
    use crate as lensweft_runtime;
    include!("../../tests/support/passive_studio_consumer.rs");
}

#[test]
fn real_host_issues_opaque_evidence_to_the_unchanged_downstream_consumer() {
    use crate::studio_evidence::Debugger;

    let mut host = Host::default();
    let (mut session, work) = host
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let mut displayed = session.open_passive(Presentation::Studio);
    let pending = session.capture_passive(&displayed).unwrap();
    let held_old = session.capture_passive(&displayed).unwrap();
    assert!(downstream::offer(&mut displayed, pending));
    assert_eq!(
        downstream::render(&displayed).view,
        View::Observed(NO_REPORT)
    );
    downstream::close(&mut displayed);
    assert_eq!(downstream::render(&displayed).view, View::Detached);
    assert!(session.capture_passive(&displayed).is_none());

    let staged = thread::spawn(move || work.execute()).join().unwrap();
    let mut rebound = session.open_passive(Presentation::Floating);
    let phase = session.capture_passive(&rebound).unwrap();
    assert!(downstream::offer(&mut rebound, phase));
    assert_eq!(downstream::render(&rebound).debugger, None);
    assert_eq!(session.status().unwrap().terminal, None);

    session.finish(staged).unwrap();
    assert_eq!(downstream::render(&rebound).view, View::Awaiting);
    assert!(!downstream::offer(&mut rebound, held_old));
    let fresh = session.capture_passive(&rebound).unwrap();

    let mut other = Host::default();
    let (elsewhere, _) = other
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    assert!(elsewhere.capture_passive(&rebound).is_none());
    let elsewhere_port = elsewhere.open_passive(Presentation::Tray);
    assert!(session.capture_passive(&elsewhere_port).is_none());

    assert!(downstream::offer(&mut rebound, fresh));
    let frame = downstream::render(&rebound);
    assert_eq!(
        frame.view,
        View::Observed(Observation {
            terminal: Some(VisibleTerminal::Completed),
            ..NO_REPORT
        })
    );
    assert_eq!(
        frame.debugger,
        Some(Debugger {
            values: ValueAvailability::BoundText,
            completed_steps: 1
        })
    );

    // A redacted terminal packet is still an attachment- and epoch-bound
    // historical sample; disconnect prevents reuse and hides cached metadata.
    let delayed = session.capture_passive(&rebound).unwrap();
    session.disconnect().unwrap();
    assert!(!downstream::offer(&mut rebound, delayed));
    assert_eq!(downstream::render(&rebound).view, View::Disconnected);
    assert_eq!(downstream::render(&rebound).debugger, None);
}

#[test]
fn terminal_fact_is_single_use_and_original_visibility_fence_retires() {
    let mut host = Host::default();
    let (mut session, work) = host
        .begin(prepare(TRIM, HashMap::new()), deadline())
        .unwrap();
    let staged = work.execute();
    assert!(session.take_terminal_fact().is_none());
    let terminal = session.finish(staged).unwrap();
    let current = session.status().unwrap().identity;
    let fact = session.take_terminal_fact().unwrap();
    let (identity, outcome, metadata, visibility) = fact.snapshot().unwrap();
    assert_eq!(identity, current);
    assert_eq!(outcome, terminal);
    assert_eq!(metadata.unwrap().state(), &State::TextCompleted);
    assert_eq!(visibility.view(), View::Awaiting);
    assert!(session.take_terminal_fact().is_none());
    session.disconnect().unwrap();
    assert_eq!(visibility.view(), View::Disconnected);
}

#[test]
fn expired_display_never_issues_a_terminal_fact_or_passive_receipt() {
    let mut host = Host::default();
    let (mut session, work) = host
        .begin(prepare(TRIM, HashMap::new()), expired())
        .unwrap();
    let actual = session.finish(work.execute()).unwrap();
    assert_eq!(actual.kind, TerminalKind::Completed);
    let endpoint = session.open_passive(Presentation::Studio);
    assert_eq!(endpoint.frame().view, View::Expired);
    assert_eq!(endpoint.frame().debugger, None);
    assert!(session.capture_passive(&endpoint).is_none());
    assert!(session.take_terminal_fact().is_none());
}

#[test]
fn exact_selected_frame_loses_no_run_and_retires_only_matching_surface() {
    use crate::observation_handoff::{Attachment, Handoff, Recovery};
    fn warm(handoff: &mut Handoff, session: &Session, name: Presentation) -> Attachment {
        let ticket = handoff.prepare(session.source(), name).unwrap();
        handoff.ready(&ticket).unwrap();
        assert!(handoff.deliver(&ticket, session.source().capture(ticket.binding()).unwrap()));
        ticket
    }

    let mut host = Host::default();
    let (mut session, work) = host
        .begin(prepare(TRIM, Default::default()), deadline())
        .unwrap();
    let mut handoff = Handoff::new(session.source());
    let old = warm(&mut handoff, &session, Presentation::Floating);
    assert!(session.selected_frame(&handoff, &old).is_none());
    handoff.commit(session.source(), &old).unwrap();
    assert!(session
        .selected_frame(&handoff, &old)
        .unwrap()
        .debugger
        .is_none());

    let (other, _) = Host::default()
        .begin(prepare(TRIM, Default::default()), deadline())
        .unwrap();
    assert!(other.selected_frame(&handoff, &old).is_none());
    assert!(matches!(
        other.recover_selected_loss(&mut handoff, &old, Some(Presentation::Studio)),
        Recovery::IgnoredStale
    ));
    assert!(session.selected_frame(&handoff, &old).is_some());

    let id = session.status().unwrap().identity;
    session.finish(work.execute()).unwrap();
    let stale = session.selected_frame(&handoff, &old).unwrap();
    assert_eq!(stale.view, View::Awaiting);
    assert!(stale.debugger.is_none());

    let Recovery::Preparing(new) =
        session.recover_selected_loss(&mut handoff, &old, Some(Presentation::Studio))
    else {
        panic!("expected one staged replacement");
    };
    assert!(session.selected_frame(&handoff, &old).is_none());
    assert!(session.selected_frame(&handoff, &new).is_none());
    handoff.ready(&new).unwrap();
    assert!(handoff.deliver(&new, session.source().capture(new.binding()).unwrap()));
    handoff
        .commit_recovery(session.source(), &new, |_| true)
        .unwrap();
    assert_eq!(
        session
            .selected_frame(&handoff, &new)
            .unwrap()
            .debugger
            .unwrap()
            .values,
        ValueAvailability::BoundText
    );
    assert_eq!(session.status().unwrap().identity, id);
    assert!(matches!(
        host.begin(prepare(TRIM, Default::default()), deadline()),
        Err(Denied::Terminal)
    ));
}
