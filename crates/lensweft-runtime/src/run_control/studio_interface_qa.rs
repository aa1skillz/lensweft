//! Independent host/renderer/recovery/history data-path witness. No Studio or S14.
#![forbid(unsafe_code)]

use super::{host::Denied, Evidence, TerminalKind};
use crate::{
    debugger_observation::{State, ValueAvailability},
    live_observation::{Presentation, Terminal, View},
    observation_handoff::{Attachment, Error, Handoff, Present, Recovery},
    terminal_history::TerminalHistory,
    text_run_session::{Host, Prepared, Session},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::time::Duration;

const WIRE: &[u8] = include_bytes!("../../examples/text/trim.lwflow");
const PIN: [u8; 32] = [
    0xef, 0x4e, 0x7d, 0xa4, 0x4e, 0xe4, 0xbb, 0x02, 0xa2, 0xd5, 0xa7, 0xbb, 0xe5, 0x24, 0x20, 0x18,
    0x8d, 0x32, 0x6c, 0xdf, 0xdb, 0x2a, 0x5a, 0x78, 0xe2, 0x80, 0x81, 0x34, 0x39, 0x29, 0xc5, 0x1b,
];

fn cutoff() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn prepared() -> Prepared {
    assert_eq!(<[u8; 32]>::from(Sha256::digest(WIRE)), PIN);
    Prepared::new(WIRE.to_vec(), Default::default(), PIN, cutoff()).unwrap()
}

fn attach(handoff: &mut Handoff, session: &Session, presentation: Presentation) -> Attachment {
    let ticket = handoff.prepare(session.source(), presentation).unwrap();
    handoff.ready(&ticket).unwrap();
    assert!(handoff.deliver(&ticket, session.source().capture(ticket.binding()).unwrap(),));
    handoff.commit(session.source(), &ticket).unwrap();
    ticket
}

#[test]
fn one_real_terminal_survives_surface_recovery_but_not_host_retirement() {
    let mut host = Host::default();
    let (mut session, work) = host.begin(prepared(), cutoff()).unwrap();
    let initial = session.status().unwrap();
    let mut history = TerminalHistory::default();
    let mut views = Handoff::new(session.source());
    let studio = attach(&mut views, &session, Presentation::Studio);
    let floating = attach(&mut views, &session, Presentation::Floating);
    let mut old_endpoint = session.open_passive(Presentation::Floating);
    let staged = work.execute();
    assert!(session.producer_quiesced().unwrap());
    assert_eq!(session.status().unwrap(), initial);
    assert!(session.take_terminal_fact().is_none());
    assert!(old_endpoint.deliver(session.capture_passive(&old_endpoint).unwrap()));
    assert!(old_endpoint.frame().debugger.is_none());
    assert!(history.summaries().next().is_none());

    let done = session.finish(staged).unwrap();
    assert_eq!(done.evidence, Evidence::Adapter);
    assert_eq!(done.kind, TerminalKind::Completed);
    let id = initial.identity;
    assert!(history.capture(id, session.take_terminal_fact().unwrap()));
    assert!(session.take_terminal_fact().is_none());
    let summary = history.summaries().next().unwrap();
    assert_eq!(summary.identity, id);
    assert_eq!(summary.terminal, done);
    assert!(summary.has_debugger_detail);
    assert_eq!(history.detail(id).unwrap().state(), &State::TextCompleted);
    let late_surface = session.source().capture(floating.binding()).unwrap();
    let late_endpoint = session.capture_passive(&old_endpoint).unwrap();

    assert!(matches!(
        views.recover_selected_loss(&studio, Some((session.source(), Presentation::Tray))),
        Recovery::IgnoredStale
    ));
    let Recovery::Preparing(fallback) =
        views.recover_selected_loss(&floating, Some((session.source(), Presentation::Studio)))
    else {
        panic!("actual selected loss should yield only a fresh pending fallback")
    };
    old_endpoint.detach();
    assert_eq!(views.view(&floating), Present::Detached);
    assert_eq!(views.view(&fallback), Present::Staged);
    assert!(!views.deliver(&fallback, late_surface));
    assert!(views
        .commit_recovery(session.source(), &fallback, |_| panic!("no readiness"))
        .is_err());
    views.ready(&fallback).unwrap();
    assert!(views
        .commit_recovery(session.source(), &fallback, |_| panic!(
            "no current receipt"
        ))
        .is_err());
    assert!(views.deliver(
        &fallback,
        session.source().capture(fallback.binding()).unwrap(),
    ));
    assert_eq!(
        views.commit(session.source(), &fallback),
        Err(Error::RecoveryAttestationRequired),
    );
    assert_eq!(
        views.commit_recovery(session.source(), &fallback, |_| false),
        Err(Error::AwaitingReady),
    );
    assert_eq!(views.view(&fallback), Present::Staged);
    views
        .commit_recovery(session.source(), &fallback, |ticket| {
            ticket.presentation() == Presentation::Studio
        })
        .unwrap();
    let mut recovered = session.open_passive(Presentation::Studio);
    assert!(!recovered.deliver(late_endpoint));
    assert!(recovered.frame().debugger.is_none());
    assert!(recovered.deliver(session.capture_passive(&recovered).unwrap()));
    assert!(matches!(
        recovered.frame().view,
        View::Observed(observation) if observation.terminal == Some(Terminal::Completed)
    ));
    let debugger = recovered.frame().debugger.unwrap();
    assert_eq!(debugger.values, ValueAvailability::BoundText);
    assert_eq!(debugger.completed_steps, 1);
    assert_eq!(history.summaries().collect::<Vec<_>>(), [summary]);
    let historical = history.view();
    let frame = historical.frames().next().unwrap();
    assert_eq!(frame.terminal, done);
    assert_eq!(frame.debugger, Some(debugger));
    assert_eq!(session.status().unwrap().identity, id);
    assert!(matches!(
        host.begin(prepared(), cutoff()),
        Err(Denied::Terminal)
    ));

    session.disconnect().unwrap();
    assert_eq!(recovered.frame().view, View::Disconnected);
    assert!(recovered.frame().debugger.is_none());
    assert!(history.detail(id).is_none());
    assert!(history.summaries().next().is_none());
    assert!(historical.frames().next().is_none());
}
