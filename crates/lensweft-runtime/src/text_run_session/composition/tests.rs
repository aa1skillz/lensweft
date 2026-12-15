//! Host-only lab. This uses real Editor output and the existing Text leaf,
//! and keeps native readiness distinct from this deterministic attestation.
use super::*;
use crate::{
    live_observation::{StopRequest as StopView, Terminal as ViewTerminal, Withheld},
    portable_text::{CheckError, Error as TextError},
    run_control::{Evidence, StopProgress, TerminalKind},
    text_run_session::{Host, Prepared, TextWork},
};
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow},
    Id, Input,
};
use lensweft_wait::{Deadline, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const TRIM: &[u8] = include_bytes!("../../../examples/text/trim.lwflow");
const REPLACE: &[u8] = include_bytes!("../../../examples/text/replace.lwflow");

fn cutoff() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn exact_save(source: &[u8]) -> (Vec<u8>, [u8; 32]) {
    let dir = tempfile::tempdir().unwrap();
    let selected = dir.path().join("editor-emitted.lwflow");
    let OpenedWorkflow::Editable(mut draft) = decode(source).unwrap() else {
        panic!("expected an editable original");
    };
    // The trusted lab selects actual bytes while the original draft is held.
    // Reopen cannot redefine the independently chosen pin.
    let selected_pin: [u8; 32] = Sha256::digest(draft.to_bytes().unwrap()).into();
    let expected_doc = draft.editor().document().clone();
    draft.save_as(&selected).unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&selected).unwrap() else {
        panic!("expected editable reopened bytes");
    };
    assert_eq!(reopened.editor().document(), &expected_doc);
    let actual = std::fs::read(selected).unwrap();
    assert_ne!(actual, source);
    assert_eq!(<[u8; 32]>::from(Sha256::digest(&actual)), selected_pin);
    (actual, selected_pin)
}

fn admitted(
    host: &mut Host,
    source: &[u8],
    inputs: HashMap<Id, Input>,
    deadline: Deadline,
) -> (Composition, TextWork) {
    let (saved, expected_pin) = exact_save(source);
    let prepared = Prepared::new(saved, inputs, expected_pin, deadline).unwrap();
    let (session, work) = host.begin(prepared, cutoff()).unwrap();
    (Composition::from_admitted(session), work)
}

fn mounted(composition: &mut Composition, view: Presentation) -> Attachment {
    let ticket = composition.prepare(view).unwrap();
    composition.ready(&ticket).unwrap();
    assert!(composition.refresh(&ticket));
    composition.commit(&ticket).unwrap();
    ticket
}

fn stop_view(composition: &Composition, ticket: &Attachment) -> StopView {
    match composition.selected_frame(ticket).unwrap().view {
        View::Observed(fact) => fact.stop,
        _ => panic!("expected current observed attachment"),
    }
}

#[test]
fn real_distinct_editor_encodings_use_original_pins_and_one_admitted_owner() {
    let input = Id::new("trimmed").unwrap();
    for (source, values) in [
        (TRIM, HashMap::new()),
        (
            REPLACE,
            HashMap::from([(input.clone(), Input::Text("private/test".into()))]),
        ),
    ] {
        let mut host = Host::default();
        let (mut composition, work) = admitted(&mut host, source, values, cutoff());
        let identity = composition.status().unwrap().identity;
        let studio = mounted(&mut composition, Presentation::Studio);
        let staged = work.execute();
        let awaiting = composition.selected_frame(&studio).unwrap();
        assert!(awaiting.debugger.is_none());
        assert!(composition.status().unwrap().terminal.is_none());
        let floating = mounted(&mut composition, Presentation::Floating);
        assert!(composition.selected_frame(&studio).is_none());
        assert!(composition.history(&studio).is_none());
        assert_eq!(
            composition.finish(staged).unwrap().kind,
            TerminalKind::Completed
        );
        let observed = composition.selected_frame(&floating).unwrap();
        assert!(
            matches!(observed.view, View::Observed(v) if v.terminal == Some(ViewTerminal::Completed))
        );
        assert_eq!(composition.status().unwrap().identity, identity);
        assert_eq!(composition.history(&floating).unwrap().frames().count(), 1);
        let duplicate = {
            let (wire, pin) = exact_save(TRIM);
            Prepared::new(wire, HashMap::new(), pin, cutoff()).unwrap()
        };
        assert!(matches!(
            host.begin(duplicate, cutoff()),
            Err(Denied::Terminal)
        ));
    }
}

#[test]
fn an_untrusted_replacement_pin_cannot_replace_the_trusted_original_selection() {
    let (old, original_pin) = exact_save(TRIM);
    let (other, _) = exact_save(REPLACE);
    assert!(matches!(
        Prepared::new(other, HashMap::new(), original_pin, cutoff()),
        Err(CheckError {
            reason: TextError::StaleRevision,
            ..
        })
    ));
    let mut modified = old;
    modified.extend_from_slice(b"\n");
    assert!(matches!(
        Prepared::new(modified, HashMap::new(), original_pin, cutoff()),
        Err(CheckError {
            reason: TextError::StaleRevision,
            ..
        })
    ));
}

#[test]
fn exact_mounted_request_acceptance_and_adapter_return_remain_distinct() {
    let mut host = Host::default();
    let (mut composition, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
    let studio = mounted(&mut composition, Presentation::Studio);
    assert!(composition.can_request_stop(&studio));
    assert!(matches!(
        composition.request_stop(&studio, |_| false),
        Err(Denied::Stale)
    ));
    assert_eq!(stop_view(&composition, &studio), StopView::Unobserved);
    let request = composition
        .request_stop(&studio, |exact| {
            exact.presentation() == Presentation::Studio
        })
        .unwrap();
    assert!(!composition.can_request_stop(&studio));
    assert_eq!(stop_view(&composition, &studio), StopView::Requested);
    assert!(composition.status().unwrap().terminal.is_none());
    composition.accept_stop(request, |_| true).unwrap();
    assert_eq!(stop_view(&composition, &studio), StopView::Accepted);
    assert!(composition.status().unwrap().terminal.is_none());
    assert!(!composition.producer_quiesced().unwrap());
    let staged = work.execute();
    assert!(composition.producer_quiesced().unwrap());
    assert!(composition.status().unwrap().terminal.is_none());
    let terminal = composition.finish(staged).unwrap();
    assert_eq!(terminal.kind, TerminalKind::ObservedStop);
    assert_eq!(terminal.evidence, Evidence::Adapter);
    assert!(
        matches!(composition.selected_frame(&studio).unwrap().view, View::Observed(v) if v.terminal == Some(ViewTerminal::ObservedStop))
    );
}

#[test]
fn exact_owner_gate_withholds_a_previously_successful_stage_after_stop_acceptance() {
    let mut host = Host::default();
    let (mut composition, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
    let studio = mounted(&mut composition, Presentation::Studio);
    let staged = std::thread::spawn(move || work.execute()).join().unwrap();
    let stop = composition.request_stop(&studio, |_| true).unwrap();
    composition.accept_stop(stop, |_| true).unwrap();
    let outcome = composition.finish(staged).unwrap();
    assert_eq!(outcome.evidence, Evidence::OwnerGate);
    assert_eq!(outcome.kind, TerminalKind::ObservedStop);
    let observed = composition.selected_frame(&studio).unwrap();
    assert!(observed.debugger.is_none());
    assert!(
        matches!(observed.view, View::Observed(v) if v.terminal == Some(ViewTerminal::PublicationWithheld(Withheld::StopAccepted)))
    );
}

#[test]
fn lost_same_source_attachment_cannot_finish_old_stop_or_bypass_recovery_attestation() {
    let mut host = Host::default();
    let (mut composition, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
    let floating = mounted(&mut composition, Presentation::Floating);
    let old = composition.request_stop(&floating, |_| true).unwrap();
    let Recovery::Preparing(restored) =
        composition.recover_selected_loss(&floating, Some(Presentation::Studio))
    else {
        panic!("expected fresh fallback");
    };
    assert!(composition.selected_frame(&floating).is_none());
    assert!(!composition.can_request_stop(&floating));
    composition.ready(&restored).unwrap();
    assert!(composition.refresh(&restored));
    assert_eq!(
        composition.commit(&restored),
        Err(HandoffError::RecoveryAttestationRequired)
    );
    assert_eq!(
        composition.commit_recovery(&restored, |_| false),
        Err(HandoffError::AwaitingReady)
    );
    composition
        .commit_recovery(&restored, |ticket| {
            ticket.presentation() == Presentation::Studio
        })
        .unwrap();
    assert!(matches!(
        composition.accept_stop(old, |_| panic!("stale ticket cannot attest")),
        Err(Denied::Stale)
    ));
    assert_eq!(stop_view(&composition, &restored), StopView::Requested);
    assert_eq!(
        composition.finish(work.execute()).unwrap().kind,
        TerminalKind::Completed
    );
    assert_eq!(composition.history(&restored).unwrap().frames().count(), 1);
    composition.disconnect().unwrap();
    assert!(composition.selected_frame(&restored).is_none());
    assert!(composition.history(&restored).is_none());
}

#[test]
fn elapsed_original_deadline_denies_late_stop_and_does_not_invent_a_leaf_return() {
    let mut host = Host::default();
    let original = Deadline::after(Duration::from_millis(750)).unwrap();
    let (mut composition, work) = admitted(&mut host, TRIM, HashMap::new(), original);
    let studio = mounted(&mut composition, Presentation::Studio);
    let intent = composition.request_stop(&studio, |_| true).unwrap();
    std::thread::sleep(original.remaining());
    assert!(original.remaining().is_zero());
    assert!(!composition.can_request_stop(&studio));
    assert!(matches!(
        composition.accept_stop(intent, |_| true),
        Err(Denied::Wait(WaitError::TimedOut))
    ));
    // The same ticket is duplicate-suppressed. A different current
    // attachment still cannot manufacture a new live deadline.
    let fresh = mounted(&mut composition, Presentation::Floating);
    assert!(!composition.can_request_stop(&fresh));
    assert!(matches!(
        composition.request_stop(&fresh, |_| true),
        Err(Denied::Wait(WaitError::TimedOut))
    ));
    assert_eq!(composition.status().unwrap().stop, StopProgress::Requested);
    assert!(composition.status().unwrap().terminal.is_none());
    let actual = composition.finish(work.execute()).unwrap();
    assert_eq!(actual.kind, TerminalKind::TimedOut);
    assert_eq!(actual.evidence, Evidence::Adapter);
}

#[test]
fn fresh_mounted_ticket_can_only_explicitly_reissue_one_pending_stop() {
    let mut host = Host::default();
    let (mut composition, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
    let gone = mounted(&mut composition, Presentation::Floating);
    let old = composition.request_stop(&gone, |_| true).unwrap();
    assert!(!composition.can_request_stop(&gone));
    assert!(matches!(
        composition.request_stop(&gone, |_| true),
        Err(Denied::Busy)
    ));
    let Recovery::Preparing(fresh) =
        composition.recover_selected_loss(&gone, Some(Presentation::Studio))
    else {
        panic!("expected new Studio attachment");
    };
    composition.ready(&fresh).unwrap();
    assert!(composition.refresh(&fresh));
    composition.commit_recovery(&fresh, |_| true).unwrap();
    assert_eq!(stop_view(&composition, &fresh), StopView::Requested);
    assert!(composition.status().unwrap().terminal.is_none());
    assert!(composition.can_request_stop(&fresh));
    assert!(matches!(
        composition.accept_stop(old, |_| panic!("old attachment")),
        Err(Denied::Stale)
    ));
    assert!(matches!(
        composition.request_stop(&fresh, |_| false),
        Err(Denied::Stale)
    ));
    let reissued = composition
        .request_stop(&fresh, |ticket| {
            ticket.presentation() == Presentation::Studio
        })
        .unwrap();
    assert!(!composition.can_request_stop(&fresh));
    assert!(matches!(
        composition.request_stop(&fresh, |_| true),
        Err(Denied::Busy)
    ));
    composition.accept_stop(reissued, |_| true).unwrap();
    assert_eq!(stop_view(&composition, &fresh), StopView::Accepted);
    assert!(composition.status().unwrap().terminal.is_none());
    assert!(composition.finish(work.execute()).unwrap().kind == TerminalKind::ObservedStop);
}

mod selected_local_health {
    use super::*;
    use crate::text_run_session::local_run_health::{Frame, ProducerState};

    #[test]
    fn staged_and_committed_health_follow_one_exact_same_owner_handoff() {
        let mut host = Host::default();
        let (mut app, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
        let identity = app.status().unwrap().identity;
        let floating = app.prepare(Presentation::Floating).unwrap();
        assert_eq!(app.selected_local_health(&floating), None);
        app.ready(&floating).unwrap();
        assert!(app.refresh(&floating));
        assert_eq!(app.selected_local_health(&floating), None);
        app.commit(&floating).unwrap();
        assert_eq!(
            app.selected_local_health(&floating),
            Some(Frame {
                producer: ProducerState::Unestablished,
                stop: StopProgress::Unrequested,
                terminal: None,
            })
        );

        let staged = work.execute();
        assert_eq!(
            app.selected_local_health(&floating),
            Some(Frame {
                producer: ProducerState::CallbackQuiesced,
                stop: StopProgress::Unrequested,
                terminal: None,
            })
        );

        let Recovery::Preparing(restored) =
            app.recover_selected_loss(&floating, Some(Presentation::Studio))
        else {
            panic!("the existing owner should prepare the scoped fallback");
        };
        assert_eq!(app.selected_local_health(&floating), None);
        assert_eq!(app.selected_local_health(&restored), None);
        app.ready(&restored).unwrap();
        assert!(app.refresh(&restored));
        assert_eq!(app.selected_local_health(&restored), None);
        assert_eq!(
            app.commit_recovery(&restored, |_| false),
            Err(HandoffError::AwaitingReady)
        );
        assert_eq!(app.selected_local_health(&restored), None);

        let terminal = app.finish(staged).unwrap();
        assert_eq!(
            (terminal.kind, terminal.evidence),
            (TerminalKind::Completed, Evidence::Adapter)
        );
        assert_eq!(app.selected_local_health(&restored), None);
        assert!(app.refresh(&restored));
        app.commit_recovery(&restored, |exact| {
            exact.presentation() == Presentation::Studio
        })
        .unwrap();
        assert_eq!(
            app.selected_local_health(&restored),
            Some(Frame {
                producer: ProducerState::CallbackQuiesced,
                stop: StopProgress::Unrequested,
                terminal: Some(terminal),
            })
        );
        assert_eq!(app.status().unwrap().identity, identity);
        assert_eq!(app.history(&restored).unwrap().frames().count(), 1);
        assert_eq!(app.selected_local_health(&floating), None);
        app.disconnect().unwrap();
        assert_eq!(app.selected_local_health(&restored), None);
    }

    #[test]
    fn selected_health_does_not_convert_stop_acceptance_to_quiescence_or_ack() {
        let mut host = Host::default();
        let (mut app, work) = admitted(&mut host, TRIM, HashMap::new(), cutoff());
        let ticket = mounted(&mut app, Presentation::Studio);
        let request = app.request_stop(&ticket, |_| true).unwrap();
        let sample = app.selected_local_health(&ticket).unwrap();
        assert_eq!(sample.producer, ProducerState::Unestablished);
        assert_eq!(sample.stop, StopProgress::Requested);
        assert_eq!(sample.terminal, None);

        app.accept_stop(request, |_| true).unwrap();
        let sample = app.selected_local_health(&ticket).unwrap();
        assert_eq!(sample.producer, ProducerState::Unestablished);
        assert_eq!(sample.stop, StopProgress::Accepted);
        assert_eq!(sample.terminal, None);

        // Abandoning the only unused Work is positive callback quiescence,
        // but there is no adapter return or authority to call it a Stop ACK.
        drop(work);
        let sample = app.selected_local_health(&ticket).unwrap();
        assert_eq!(sample.producer, ProducerState::CallbackQuiesced);
        assert_eq!(sample.stop, StopProgress::Accepted);
        assert_eq!(sample.terminal, None);
        assert_eq!(app.history(&ticket).unwrap().frames().count(), 0);
    }
}
