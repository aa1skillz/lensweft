use super::*;
use crate::{
    debugger_observation::{CurrentStep, State, ValueAvailability},
    live_observation::Presentation,
    run_control::{Evidence, TerminalKind},
    text_run_session::{Host, Prepared, Session, TextWork},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, thread, time::Duration};

const TRIM: &[u8] = include_bytes!("../../examples/text/trim.lwflow");
const NAME: &[u8] = include_bytes!("../../examples/text/sanitize_filename.lwflow");

fn begin(wire: &[u8], display_until: Deadline) -> (Session, TextWork) {
    let prepared = Prepared::new(
        wire.to_owned(),
        HashMap::new(),
        Sha256::digest(wire).into(),
        Deadline::after(Duration::from_secs(10)).unwrap(),
    )
    .unwrap();
    Host::default().begin(prepared, display_until).unwrap()
}

fn start() -> (Session, TextWork) {
    begin(TRIM, Deadline::after(Duration::from_secs(10)).unwrap())
}

fn capture(history: &mut TerminalHistory, session: &mut Session) -> RunIdentity {
    let identity = session.status().unwrap().identity;
    assert!(history.capture(identity, session.take_terminal_fact().unwrap()));
    identity
}

#[test]
fn no_history_before_owner_commit_and_actual_detail_is_metadata_only() {
    let (mut session, work) = start();
    let mut history = TerminalHistory::default();
    assert!(session.take_terminal_fact().is_none());
    let staged = work.execute();
    assert!(session.producer_quiesced().unwrap());
    assert!(session.take_terminal_fact().is_none());

    let terminal = session.finish(staged).unwrap();
    let identity = capture(&mut history, &mut session);
    assert_eq!(terminal.kind, TerminalKind::Completed);
    assert_eq!(terminal.evidence, Evidence::Adapter);
    assert_eq!(
        history.summaries().collect::<Vec<_>>(),
        [Summary {
            identity,
            terminal,
            has_debugger_detail: true
        }]
    );
    let detail = history.detail(identity).unwrap();
    assert_eq!(detail.state(), &State::TextCompleted);
    assert_eq!(detail.current_step(), CurrentStep::NoActiveFrameObserved);
    assert_eq!(detail.value_availability(), ValueAvailability::BoundText);
    assert_eq!(detail.history()[0].node().as_str(), "cleanCode");
    assert!(!format!("{detail:?}").contains("Đơn/2026/08"));
    assert_eq!(
        history.view().frames().collect::<Vec<_>>(),
        [HistoryFrame {
            terminal,
            debugger: Some(Debugger {
                values: ValueAvailability::BoundText,
                completed_steps: 1,
            }),
            refusal: None,
        }]
    );
    let public_detail = format!("{:?}", history.view().frames().next().unwrap());
    assert!(!public_detail.contains("cleanCode"));
    assert!(!public_detail.contains("Đơn/2026/08"));
    assert!(session.take_terminal_fact().is_none());
}

#[test]
fn owner_veto_is_historical_terminal_without_a_completed_debugger_frame() {
    let (mut session, work) = start();
    let staged = work.execute();
    let request = session.request_stop().unwrap();
    session.accept_stop(request).unwrap();
    let terminal = session.finish(staged).unwrap();
    assert_eq!(terminal.kind, TerminalKind::ObservedStop);
    assert_eq!(terminal.evidence, Evidence::OwnerGate);
    let mut endpoint = session.open_passive(Presentation::Studio);
    assert!(endpoint.deliver(session.capture_passive(&endpoint).unwrap()));
    assert!(endpoint.frame().debugger.is_none());
    assert_eq!(endpoint.frame().adapter_refusal(), None);
    let mut history = TerminalHistory::default();
    let identity = capture(&mut history, &mut session);
    assert_eq!(
        history.summaries().collect::<Vec<_>>(),
        [Summary {
            identity,
            terminal,
            has_debugger_detail: false
        }]
    );
    assert!(history.detail(identity).is_none());
    assert_eq!(
        history.view().frames().collect::<Vec<_>>(),
        [HistoryFrame {
            terminal,
            debugger: None,
            refusal: None,
        }]
    );
}

#[test]
fn disconnect_withholds_same_pin_history_but_a_surface_detach_does_not() {
    let (mut first, work) = start();
    first.finish(work.execute()).unwrap();
    let mut history = TerminalHistory::default();
    let old = capture(&mut history, &mut first);

    let mut surface = first.open_passive(Presentation::Floating);
    assert!(surface.deliver(first.capture_passive(&surface).unwrap()));
    surface.detach();
    assert!(history.detail(old).is_some());
    let recorded = history.summaries().next().unwrap();
    let passive = history.view();
    assert_eq!(passive.frames().count(), 1);

    first.disconnect().unwrap();
    assert_eq!(passive.frames().count(), 0);
    assert!(history.detail(old).is_none());
    assert!(history.summaries().next().is_none());
    assert_eq!(recorded.identity, old); // no promise to recall a copy
    history.prune();
    assert!(history.rows.is_empty());

    let (mut next, work) = start();
    let identity = next.status().unwrap().identity;
    assert_ne!(old, identity);
    assert_eq!(old.revision, identity.revision);
    next.finish(work.execute()).unwrap();
    assert!(!history.capture(old, next.take_terminal_fact().unwrap()));
    assert!(history.detail(identity).is_none());
    assert!(history.detail(old).is_none());
    assert!(next.take_terminal_fact().is_none());
}

#[test]
fn original_cutoff_is_rechecked_at_capture_and_when_history_is_read() {
    let cutoff = Deadline::after(Duration::from_millis(250)).unwrap();
    let (mut first, work) = begin(TRIM, cutoff);
    first.finish(work.execute()).unwrap();
    let mut history = TerminalHistory::default();
    let old = capture(&mut history, &mut first);
    assert!(history.detail(old).is_some());

    let (mut second, work) = begin(NAME, cutoff);
    second.finish(work.execute()).unwrap();
    let identity = second.status().unwrap().identity;
    let deferred = second.take_terminal_fact().unwrap();
    let already_borrowed = history.view();
    thread::sleep(cutoff.remaining());
    assert_eq!(already_borrowed.frames().count(), 0);
    assert_eq!(history.rows.len(), 1); // Read must hide expired data before prune.
    assert!(history.summaries().next().is_none());
    assert!(history.detail(old).is_none());
    assert!(!history.capture(identity, deferred));
    assert!(history.detail(identity).is_none());
    assert!(history.rows.is_empty());
}

#[test]
fn oldest_rows_evict_and_cannot_be_reinserted() {
    let mut history = TerminalHistory::default();
    let mut sessions = Vec::new();
    let mut identities = Vec::new();
    for _ in 0..MAX_TERMINALS + 2 {
        let (mut session, work) = start();
        session.finish(work.execute()).unwrap();
        identities.push(capture(&mut history, &mut session));
        // Keep each independently authorized observation Source live.
        sessions.push(session);
    }
    let expected: Vec<_> = identities[2..].iter().rev().copied().collect();
    let visible: Vec<_> = history
        .summaries()
        .map(|summary| summary.identity)
        .collect();
    assert_eq!(visible, expected);
    assert_eq!(history.rows.len(), MAX_TERMINALS);
    assert_eq!(history.view().frames().count(), MAX_TERMINALS);
    assert!(history.detail(identities[0]).is_none());
    assert!(history.detail(identities[1]).is_none());
    assert!(sessions[0].take_terminal_fact().is_none());
    drop(sessions);
    assert!(history.summaries().next().is_none());
    history.prune();
    assert!(history.rows.is_empty());
}

#[test]
fn actual_adapter_refusal_is_redacted_in_live_and_historical_details() {
    use crate::portable_text::Error;
    let mut workflow: serde_json::Value = serde_json::from_slice(NAME).unwrap();
    workflow["body"][0]["inputs"]["text"] =
        serde_json::json!({"kind":"literal","value":{"type":"Text","value":"..."}});
    let wire = serde_json::to_vec(&workflow).unwrap();
    let (mut session, work) = begin(&wire, Deadline::after(Duration::from_secs(10)).unwrap());
    let mut endpoint = session.open_passive(Presentation::Studio);
    assert!(endpoint.deliver(session.capture_passive(&endpoint).unwrap()));
    assert_eq!(endpoint.frame().adapter_refusal(), None);
    let staged = work.execute();
    assert_eq!(endpoint.frame().adapter_refusal(), None);
    let observed = session.finish(staged).unwrap();
    // Old receiver state cannot show refused details until the new packet.
    assert_eq!(endpoint.frame().adapter_refusal(), None);
    assert!(endpoint.deliver(session.capture_passive(&endpoint).unwrap()));
    assert_eq!(
        endpoint.frame().adapter_refusal(),
        Some(AdapterRefusal::EmptyFilename)
    );
    assert_eq!(observed.kind, TerminalKind::Refused);
    assert_eq!(observed.evidence, Evidence::Adapter);
    let mut history = TerminalHistory::default();
    let id = capture(&mut history, &mut session);
    assert_eq!(
        history.detail(id).unwrap().state(),
        &State::TextRefused(Error::EmptyFilename)
    );
    assert_eq!(
        history.view().frames().next(),
        Some(HistoryFrame {
            terminal: observed,
            debugger: Some(Debugger {
                values: ValueAvailability::NotProduced,
                completed_steps: 0,
            }),
            refusal: Some(AdapterRefusal::EmptyFilename),
        })
    );
    let borrowed = history.view();
    session.disconnect().unwrap();
    assert_eq!(endpoint.frame().view, View::Disconnected);
    assert_eq!(endpoint.frame().adapter_refusal(), None);
    assert!(endpoint.frame().debugger.is_none());
    assert_eq!(borrowed.frames().count(), 0);
}
