//! Independent, process-local Wave L host/handoff tests. Not Studio or S14.
#![forbid(unsafe_code)]

use super::{host::Denied, Evidence, StopProgress, TerminalKind};
use crate::{
    debugger_observation::{State, ValueAvailability},
    live_observation::{Effect, Observation, Presentation, StopRequest, Terminal, View, Withheld},
    observation_handoff::{Attachment, Error as HandoffError, Handoff, Present},
    portable_text::Error,
    text_run_session::{Host, Prepared, Session, TextWork},
};
use lensweft_wait::Deadline;
use sha2::{Digest, Sha256};
use std::time::Duration;

const TRIM: &[u8] = include_bytes!("../../examples/text/trim.lwflow");
const SUGGEST: &[u8] = include_bytes!("../../examples/text/sanitize_filename.lwflow");
const TRIM_PIN: [u8; 32] = [
    0xef, 0x4e, 0x7d, 0xa4, 0x4e, 0xe4, 0xbb, 0x02, 0xa2, 0xd5, 0xa7, 0xbb, 0xe5, 0x24, 0x20, 0x18,
    0x8d, 0x32, 0x6c, 0xdf, 0xdb, 0x2a, 0x5a, 0x78, 0xe2, 0x80, 0x81, 0x34, 0x39, 0x29, 0xc5, 0x1b,
];

fn cutoff() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}
fn frozen_trim() -> Prepared {
    assert_eq!(<[u8; 32]>::from(Sha256::digest(TRIM)), TRIM_PIN);
    Prepared::new(TRIM.to_vec(), Default::default(), TRIM_PIN, cutoff()).unwrap()
}
fn begin(host: &mut Host) -> (Session, TextWork) {
    host.begin(frozen_trim(), cutoff()).unwrap()
}
fn refresh(handoff: &mut Handoff, session: &Session, attachment: &Attachment) {
    let observation = session.source().capture(attachment.binding()).unwrap();
    assert!(handoff.deliver(attachment, observation));
}
fn initial_studio(session: &Session) -> (Handoff, Attachment) {
    let mut surfaces = Handoff::new(session.source());
    let studio = surfaces
        .prepare(session.source(), Presentation::Studio)
        .unwrap();
    refresh(&mut surfaces, session, &studio);
    surfaces.ready(&studio).unwrap();
    surfaces.commit(session.source(), &studio).unwrap();
    (surfaces, studio)
}
fn observation(stop: StopRequest, terminal: Option<Terminal>) -> Present {
    Present::Selected(View::Observed(Observation {
        stop,
        terminal,
        effect: Effect::Unreported,
    }))
}

#[test]
fn accepted_stop_supersedes_a_prepared_surface_without_releasing_a_staged_leaf() {
    let mut host = Host::default();
    let (mut session, work) = begin(&mut host);
    let identity = session.status().unwrap().identity;
    let (mut views, studio) = initial_studio(&session);
    let replacement = views
        .prepare(session.source(), Presentation::Floating)
        .unwrap();
    views.ready(&replacement).unwrap();
    refresh(&mut views, &session, &replacement);
    assert_eq!(views.view(&replacement), Present::Staged);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Unobserved, None)
    );

    assert!(!session.producer_quiesced().unwrap());
    let staged = work.execute(); // real Trim has staged, but there is no public result
    assert!(session.producer_quiesced().unwrap());
    assert!(session.debugger().is_none());
    let request = session.request_stop().unwrap();
    refresh(&mut views, &session, &studio);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Requested, None)
    );
    assert_eq!(session.status().unwrap().stop, StopProgress::Requested);

    session.accept_stop(request).unwrap();
    assert_eq!(session.status().unwrap().terminal, None);
    assert_eq!(
        views.commit(session.source(), &replacement),
        Err(HandoffError::AwaitingObservation)
    );
    assert!(matches!(views.view(&studio), Present::Selected(_)));
    assert_eq!(views.view(&replacement), Present::Staged);
    refresh(&mut views, &session, &replacement);
    views.commit(session.source(), &replacement).unwrap();
    assert_eq!(views.view(&studio), Present::Detached);
    assert_eq!(
        views.view(&replacement),
        observation(StopRequest::Accepted, None)
    );

    let stopped = session.finish(staged).unwrap();
    assert_eq!(stopped.evidence, Evidence::OwnerGate);
    assert!(session.debugger().is_none());
    refresh(&mut views, &session, &replacement);
    assert_eq!(
        views.view(&replacement),
        observation(
            StopRequest::Accepted,
            Some(Terminal::PublicationWithheld(Withheld::StopAccepted))
        )
    );
    assert_eq!(session.status().unwrap().identity, identity);
    assert!(matches!(
        host.begin(frozen_trim(), cutoff()),
        Err(Denied::Terminal)
    ));
}

#[test]
fn attachment_loss_is_not_stop_and_old_same_pin_session_cannot_rebind() {
    let mut old_host = Host::default();
    let (mut old, old_work) = begin(&mut old_host);
    let old_status = old.status().unwrap();
    let (mut old_views, studio) = initial_studio(&old);
    let prior = old.source().capture(studio.binding()).unwrap();
    assert!(old_views.disconnect(&studio));
    assert_eq!(old.status().unwrap(), old_status);
    let staged = old_work.execute();
    old.disconnect().unwrap();

    let mut current_host = Host::default();
    let (mut current, work) = begin(&mut current_host);
    let (mut views, current_studio) = initial_studio(&current);
    assert_eq!(
        current.status().unwrap().identity.revision,
        old_status.identity.revision
    );
    assert_ne!(current.status().unwrap().identity, old_status.identity);
    assert!(!views.deliver(&current_studio, prior));
    assert!(matches!(current.finish(staged), Err(Denied::Stale)));
    assert_eq!(current.status().unwrap().terminal, None);
    assert!(current.debugger().is_none());
    assert_eq!(
        current.finish(work.execute()).unwrap().kind,
        TerminalKind::Completed
    );
    refresh(&mut views, &current, &current_studio);
    assert_eq!(
        views.view(&current_studio),
        observation(StopRequest::Unobserved, Some(Terminal::Completed))
    );
}

#[test]
fn exact_pin_and_malformed_admission_are_refusals_not_action_returns() {
    let mut changed = TRIM.to_vec();
    changed.extend_from_slice(b"\n");
    let stale = Prepared::new(changed, Default::default(), TRIM_PIN, cutoff())
        .err()
        .unwrap();
    assert_eq!(stale.reason, Error::StaleRevision);
    assert!(stale.issues.is_empty());
    let incomplete_json = b"{";
    let invalid = Prepared::new(
        incomplete_json.to_vec(),
        Default::default(),
        Sha256::digest(incomplete_json).into(),
        cutoff(),
    )
    .err()
    .unwrap();
    assert_eq!(invalid.reason, Error::InvalidBinding);
    assert!(invalid.issues.is_empty());
    let mut host = Host::default();
    let (session, _work) = begin(&mut host);
    let (views, studio) = initial_studio(&session);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Unobserved, None)
    );
    assert!(session.debugger().is_none());
    assert!(matches!(
        host.begin(frozen_trim(), cutoff()),
        Err(Denied::Busy)
    ));
}

#[test]
fn adapter_failure_has_scoped_debugger_metadata_without_a_completed_frame() {
    let mut wire: serde_json::Value = serde_json::from_slice(SUGGEST).unwrap();
    wire["body"][0]["inputs"]["text"]["value"]["value"] = " . ".into();
    let wire = serde_json::to_vec(&wire).unwrap();
    let pin = Sha256::digest(&wire).into();
    let prepared = Prepared::new(wire, Default::default(), pin, cutoff()).unwrap();
    let mut host = Host::default();
    let (mut session, work) = host.begin(prepared, cutoff()).unwrap();
    let (mut views, studio) = initial_studio(&session);
    let staged = work.execute();
    assert!(session.debugger().is_none());
    let outcome = session.finish(staged).unwrap();
    assert_eq!(outcome.evidence, Evidence::Adapter);
    assert_eq!(outcome.kind, TerminalKind::Refused);
    let snapshot = session.debugger().unwrap();
    assert_eq!(snapshot.state(), &State::TextRefused(Error::EmptyFilename));
    assert_eq!(
        snapshot.value_availability(),
        ValueAvailability::NotProduced
    );
    assert!(snapshot.history().is_empty());
    refresh(&mut views, &session, &studio);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Unobserved, Some(Terminal::Refused))
    );
}

#[test]
fn accepted_request_and_local_producer_exit_precede_the_actual_stop_return() {
    let mut host = Host::default();
    let (mut session, work) = begin(&mut host);
    let (mut views, studio) = initial_studio(&session);
    let request = session.request_stop().unwrap();
    session.accept_stop(request).unwrap();
    assert!(!session.producer_quiesced().unwrap());
    refresh(&mut views, &session, &studio);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Accepted, None)
    );

    let returned = work.execute();
    assert!(session.producer_quiesced().unwrap());
    assert_eq!(session.status().unwrap().terminal, None);
    assert!(session.debugger().is_none());
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Accepted, None)
    );
    let terminal = session.finish(returned).unwrap();
    assert_eq!(terminal.evidence, Evidence::Adapter);
    assert_eq!(terminal.kind, TerminalKind::ObservedStop);
    refresh(&mut views, &session, &studio);
    assert_eq!(
        views.view(&studio),
        observation(StopRequest::Accepted, Some(Terminal::ObservedStop))
    );
}
