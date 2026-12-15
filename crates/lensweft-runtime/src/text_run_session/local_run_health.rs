//! Host-local, passive read of the existing one-attempt producer.
//! Not an OS worker, fleet, heartbeat, Stop acknowledgement or effect verdict.
#![forbid(unsafe_code)]

use super::Session;
use crate::{
    live_observation::{Presentation, Receiver, View},
    run_control::{StopProgress, Terminal},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProducerState {
    /// No positive quiescence witness. This says nothing about liveness.
    Unestablished,
    /// The sole in-process callback cannot run or re-enter. It may never
    /// have started. This does not settle a staged or external effect.
    CallbackQuiesced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) producer: ProducerState,
    pub(crate) stop: StopProgress,
    /// Committed by the owner, not merely staged by the producer.
    pub(crate) terminal: Option<Terminal>,
}

/// Borrowed, same-invocation read port. No constructor, owner, payload,
/// elapsed timer, identity, or command crosses into a consumer.
pub(crate) struct LocalRunHealth<'a> {
    session: &'a Session,
    scope: Receiver,
}

impl Session {
    /// Only the trusted admitted session may issue this port. The original
    /// display scope applies; this is not a selected native-surface witness.
    pub(crate) fn local_run_health(&self) -> LocalRunHealth<'_> {
        let mut scope = Receiver::default();
        // This binding is only a freshness/retirement fence. It never
        // receives an observation packet or changes surface selection.
        scope.bind(&self.source, Presentation::Studio);
        LocalRunHealth {
            session: self,
            scope,
        }
    }
}

impl LocalRunHealth<'_> {
    fn in_scope(&self) -> bool {
        self.session.display_live() && matches!(self.scope.view(), View::Awaiting)
    }

    /// One coherent, nonblocking owner observation. Absence is neutral:
    /// no authority, disconnect, expiry, contention and stale identity
    /// never manufacture a health, terminal, or stopped indication.
    pub(crate) fn read(&self) -> Option<Frame> {
        if !self.in_scope() {
            return None;
        }
        let sample = self
            .session
            .owner
            .local_health_sample(self.session.identity)?;
        self.in_scope().then_some(Frame {
            producer: if sample.producer_quiesced {
                ProducerState::CallbackQuiesced
            } else {
                ProducerState::Unestablished
            },
            stop: sample.stop,
            terminal: sample.terminal,
        })
    }

    /// Detach only this read port. No request, retirement or launch.
    pub(crate) fn detach(&mut self) {
        self.scope.detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        live_observation::Retirement,
        run_control::{Evidence, TerminalKind},
        text_run_session::{Host, Prepared, TextWork},
    };
    use lensweft_wait::Deadline;
    use sha2::{Digest, Sha256};
    use std::time::Duration;

    const WIRE: &[u8] = include_bytes!("../../examples/text/trim.lwflow");

    fn deadline() -> Deadline {
        Deadline::after(Duration::from_secs(30)).unwrap()
    }

    fn begin(display: Deadline) -> (Session, TextWork) {
        let prepared = Prepared::new(
            WIRE.to_vec(),
            Default::default(),
            Sha256::digest(WIRE).into(),
            deadline(),
        )
        .unwrap();
        Host::default().begin(prepared, display).unwrap()
    }

    fn frame(session: &Session) -> Frame {
        session.local_run_health().read().unwrap()
    }

    #[test]
    fn staged_text_does_not_become_terminal_until_the_existing_owner_commits() {
        let (mut session, work) = begin(deadline());
        assert_eq!(
            frame(&session),
            Frame {
                producer: ProducerState::Unestablished,
                stop: StopProgress::Unrequested,
                terminal: None
            }
        );
        let staged = work.execute();
        assert_eq!(
            frame(&session),
            Frame {
                producer: ProducerState::CallbackQuiesced,
                stop: StopProgress::Unrequested,
                terminal: None
            }
        );
        let terminal = session.finish(staged).unwrap();
        assert_eq!(
            terminal,
            Terminal {
                kind: TerminalKind::Completed,
                evidence: Evidence::Adapter
            }
        );
        assert_eq!(frame(&session).terminal, Some(terminal));
        assert_eq!(frame(&session).producer, ProducerState::CallbackQuiesced);
        assert_eq!(
            session
                .owner
                .result(session.identity)
                .unwrap()
                .unwrap()
                .value,
            "Đơn/2026/08"
        );
    }

    #[test]
    fn requested_and_accepted_stop_are_not_producer_quiescence_or_terminal() {
        let (mut session, work) = begin(deadline());
        let request = session.request_stop().unwrap();
        assert_eq!(
            frame(&session),
            Frame {
                producer: ProducerState::Unestablished,
                stop: StopProgress::Requested,
                terminal: None
            }
        );
        session.accept_stop(request).unwrap();
        assert_eq!(
            frame(&session),
            Frame {
                producer: ProducerState::Unestablished,
                stop: StopProgress::Accepted,
                terminal: None
            }
        );
        // An unused Work can retire too. That is not an adapter return, an
        // ACK, or proof that execution ever started.
        drop(work);
        assert_eq!(
            frame(&session),
            Frame {
                producer: ProducerState::CallbackQuiesced,
                stop: StopProgress::Accepted,
                terminal: None
            }
        );
    }

    #[test]
    fn detached_reader_never_sees_outcomes_and_cannot_change_the_owner() {
        let (mut session, work) = begin(deadline());
        let other = session.local_run_health();
        let mut detached = session.local_run_health();
        assert_eq!(other.read(), detached.read());
        detached.detach();
        assert_eq!(detached.read(), None);
        assert_eq!(other.read().unwrap().stop, StopProgress::Unrequested);
        assert_eq!(
            session.finish(work.execute()).unwrap().kind,
            TerminalKind::Completed
        );
    }

    #[test]
    fn revoked_disconnected_expired_and_stale_views_release_no_facts() {
        let (mut revoked, _) = begin(deadline());
        assert!(revoked.local_run_health().read().is_some());
        revoked.source.retire(Retirement::Revoked);
        assert_eq!(revoked.local_run_health().read(), None);

        let (mut disconnected, work) = begin(deadline());
        disconnected.finish(work.execute()).unwrap();
        assert!(frame(&disconnected).terminal.is_some());
        disconnected.disconnect().unwrap();
        assert_eq!(disconnected.local_run_health().read(), None);

        let cutoff = Deadline::after(Duration::from_millis(10)).unwrap();
        std::thread::sleep(cutoff.remaining());
        assert!(cutoff.remaining().is_zero());
        let (expired, _) = begin(cutoff);
        assert_eq!(expired.local_run_health().read(), None);

        let (stale, _unused) = begin(deadline());
        assert!(stale.local_run_health().read().is_some());
        let same_revision = stale.identity.revision;
        let _new_selection = stale.owner.select(same_revision).unwrap();
        assert_eq!(stale.local_run_health().read(), None);
    }
}
