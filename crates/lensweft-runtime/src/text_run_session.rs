//! Private one-action Portable Text lab host. No route from Studio, F5,
//! workflow commands, a broker or a renderer to this module. This host holds no
//! grant, persistence or external effect capability.
#![forbid(unsafe_code)]

use crate::{
    debugger_observation::Snapshot,
    live_observation::{
        ControlProjectionError, Presentation, Receiver, RecordError, Retirement,
        RunIdentity as ViewIdentity, Source,
    },
    observation_handoff::{Attachment, Handoff, Present, Recovery},
    portable_text::{self, CheckError, Error, Request},
    run_control::{
        host::{Delivery, Denied, Fault, Owner, StopRequest, Work},
        Connection, Evidence, RunIdentity, Status, Terminal,
    },
    Bound,
};
use lensweft_editor::{Id, Input};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use std::{collections::HashMap, sync::Arc};

pub(crate) mod composition;
#[allow(
    dead_code,
    reason = "passive health reader awaiting an authorized trusted operator composition"
)]
pub(crate) mod local_run_health;
pub mod studio_evidence;
use studio_evidence::{Endpoint, Frame, Packet};

struct Frozen {
    wire: Vec<u8>,
    inputs: HashMap<Id, Input>,
}

impl Frozen {
    fn request<'a>(
        &'a self,
        pin: [u8; 32],
        control: &'a WaitControl,
        deadline: Deadline,
    ) -> Request<'a> {
        Request {
            workflow: &self.wire,
            revision_hash: pin,
            inputs: &self.inputs,
            control,
            deadline,
        }
    }
}

/// Own the exact reviewed wire and arguments before admission. Not a grant or
/// a replayable plan. Admission and execution keep the original absolute deadline.
pub(crate) struct Prepared {
    frozen: Frozen,
    selected_pin: [u8; 32],
    action_deadline: Deadline,
}

impl Prepared {
    pub(crate) fn new(
        wire: Vec<u8>,
        inputs: HashMap<Id, Input>,
        selected_pin: [u8; 32],
        action_deadline: Deadline,
    ) -> Result<Self, CheckError> {
        let frozen = Frozen { wire, inputs };
        // No attempt exists yet. Use this local latch only for the pure
        // admission check; the actual work uses the owner's control below.
        let check = StopSignal::default().control();
        portable_text::check_bindings(frozen.request(selected_pin, &check, action_deadline))?;
        Ok(Self {
            frozen,
            selected_pin,
            action_deadline,
        })
    }
}

/// Private host admission slot. Keep one Host per approved lab invocation.
/// A repeated begin cannot re-select, fabricate a second owner, or run again.
#[derive(Default)]
pub(crate) struct Host {
    owner: Arc<Owner<Bound<String>>>,
    admitted: Option<RunIdentity>,
}

impl Host {
    pub(crate) fn begin(
        &mut self,
        prepared: Prepared,
        display_until: Deadline,
    ) -> Result<(Session, TextWork), Denied> {
        if let Some(current) = self.admitted {
            let actual = self.owner.status(current)?;
            return Err(match (actual.connection, actual.terminal) {
                (Connection::Disconnected, _) => Denied::Disconnected,
                (_, Some(_)) => Denied::Terminal,
                _ => Denied::Busy,
            });
        }
        let selection = self.owner.select(prepared.selected_pin)?;
        let work = self
            .owner
            .start(selection, prepared.frozen, prepared.action_deadline)?;
        let identity = work.identity();
        self.admitted = Some(identity);
        let mut session = Session {
            owner: self.owner.clone(),
            identity,
            source: Source::new(
                ViewIdentity::new(identity.run, identity.attempt, identity.revision),
                display_until,
            ),
            display_until,
            debugger: None,
            terminal_fact_taken: false,
            display_connected: true,
        };
        session.refresh_observations();
        Ok((session, TextWork(work)))
    }
}

/// Trusted invocation handle for final publication and observation metadata.
/// A renderer receives neither this Session nor TextWork.
pub(crate) struct Session {
    owner: Arc<Owner<Bound<String>>>,
    identity: RunIdentity,
    source: Source,
    display_until: Deadline,
    debugger: Option<Arc<Snapshot>>,
    terminal_fact_taken: bool,
    display_connected: bool,
}

/// Move to the trusted worker and consume once. Not available from a view.
pub(crate) struct TextWork(Work<Frozen>);

/// Staged and still private. A successful leaf cannot be consumed by any view
/// until the same invocation's owner publishes it.
pub(crate) struct Staged {
    delivery: Delivery<Bound<String>>,
    failure: Option<Error>,
}

impl TextWork {
    pub(crate) fn execute(self) -> Staged {
        let mut failure = None;
        let delivery = self.0.stage(|frozen, pin, control, deadline| {
            let mut slot = None;
            match portable_text::execute(frozen.request(pin, control, deadline), &mut slot) {
                Ok(()) => slot.ok_or(Fault::Refused),
                Err(error) => {
                    let fault = match error {
                        Error::Wait(reason) => Fault::Wait(reason),
                        Error::StaleRevision => Fault::StaleRevision,
                        _ => Fault::Refused,
                    };
                    failure = Some(error);
                    Err(fault)
                }
            }
        });
        Staged { delivery, failure }
    }
}

impl Session {
    pub(crate) fn source(&self) -> &Source {
        &self.source
    }

    pub(crate) fn status(&self) -> Result<Status, Denied> {
        self.owner.status(self.identity)
    }

    /// Evidence scoped to this single in-process producer. An unused permit
    /// can also quiesce; neither case asserts a Stop ACK or terminal result.
    pub(crate) fn producer_quiesced(&self) -> Result<bool, Denied> {
        self.owner.producer_quiesced(self.identity)
    }

    /// Post-publication debugger metadata only; no candidate binding or Text.
    /// This snapshot is limited to the host's original display scope.
    pub(crate) fn debugger(&self) -> Option<&Snapshot> {
        self.display_live()
            .then_some(self.debugger.as_deref())
            .flatten()
    }

    fn display_live(&self) -> bool {
        self.display_connected && !self.display_until.remaining().is_zero()
    }

    /// The trusted coordinator issues a passive view for this original source.
    /// Choosing/creating native surfaces and readiness is not done here.
    pub(crate) fn open_passive(&self, presentation: Presentation) -> Endpoint {
        Endpoint::open(&self.source, presentation)
    }

    pub(crate) fn capture_passive(&self, endpoint: &Endpoint) -> Option<Packet> {
        endpoint.capture(&self.source, self.debugger())
    }

    /// Trusted handoff read: not an owned observer for a detached controller.
    /// Both handoff selection and the session's exact source are required.
    /// A current receipt is necessary before showing committed metadata.
    pub(crate) fn selected_frame(
        &self,
        handoff: &Handoff,
        attachment: &Attachment,
    ) -> Option<Frame> {
        if !self.source.owns_binding(attachment.binding()) {
            return None;
        }
        let Present::Selected(view) = handoff.view(attachment) else {
            return None;
        };
        Some(Frame::from_selected(view, self.debugger()))
    }

    /// An exact native-surface loss notice may only change presentation.
    /// Check the source before allowing it to invalidate the selected view.
    pub(crate) fn recover_selected_loss(
        &self,
        handoff: &mut Handoff,
        lost: &Attachment,
        fallback: Option<Presentation>,
    ) -> Recovery {
        if !self.source.owns_binding(lost.binding()) {
            return Recovery::IgnoredStale;
        }
        handoff.recover_selected_loss(lost, fallback.map(|mode| (&self.source, mode)))
    }

    /// Restricted in-process history input. Take once; no arbitrary row mint,
    /// no replay after discard or eviction, no extension of display scope.
    pub(crate) fn take_terminal_fact(&mut self) -> Option<TerminalFact<'_>> {
        if self.terminal_fact_taken || !self.display_live() {
            return None;
        }
        let status = self.status().ok()?;
        if status.connection != Connection::Connected || status.terminal.is_none() {
            return None;
        }
        self.terminal_fact_taken = true;
        Some(TerminalFact(self))
    }

    /// An explicit trusted host method, never triggered by view attach/detach.
    pub(crate) fn request_stop(&mut self) -> Result<StopRequest, Denied> {
        let request = self.owner.request_stop(self.identity)?;
        self.refresh_observations();
        Ok(request)
    }

    pub(crate) fn accept_stop(&mut self, request: StopRequest) -> Result<(), Denied> {
        self.owner.accept_stop(request)?;
        self.refresh_observations();
        Ok(())
    }

    /// Verify this delivery against the same invocation under the existing
    /// owner's terminal gate. A renderer cannot obtain a staged binding.
    pub(crate) fn finish(&mut self, staged: Staged) -> Result<Terminal, Denied> {
        let terminal = self.owner.compare_and_publish(&staged.delivery)?;
        self.refresh_observations();
        if self.display_connected
            && !self.display_until.remaining().is_zero()
            && terminal.evidence == Evidence::Adapter
        {
            let pin = self.identity.revision;
            self.debugger = match staged.failure {
                Some(error) => Snapshot::from_text_return(pin, pin, true, Err(error), None).ok(),
                None => self
                    .owner
                    .result(self.identity)
                    .ok()
                    .flatten()
                    .and_then(|bound| {
                        Snapshot::from_text_return(pin, pin, true, Ok(()), Some(&bound.node_id))
                            .ok()
                    }),
            }
            .map(Arc::new);
        }
        Ok(terminal)
    }

    pub(crate) fn disconnect(&mut self) -> Result<(), Denied> {
        let result = self.owner.disconnect(self.identity);
        // Denial must not retain an apparently connected view.
        self.close_display();
        result
    }

    fn close_display(&mut self) {
        self.source.retire(Retirement::Disconnected);
        self.debugger = None;
        self.display_connected = false;
    }

    fn refresh_observations(&mut self) {
        match self
            .status()
            .ok()
            .map(|status| self.source.record_control_status(status))
        {
            Some(Ok(()) | Err(ControlProjectionError::Record(RecordError::Unavailable))) => (),
            // Invalid/stale metadata fails closed without inventing action
            // failure, or undoing an already accepted owner decision.
            _ => self.close_display(),
        }
    }
}

/// Unforgeable in-process record of terminal eligibility for one Session.
/// This is not a public or durable capability. The receiver is only a
/// visibility fence, not an installed view or native readiness witness.
pub(crate) struct TerminalFact<'a>(&'a Session);

impl TerminalFact<'_> {
    pub(crate) fn snapshot(
        self,
    ) -> Option<(RunIdentity, Terminal, Option<Arc<Snapshot>>, Receiver)> {
        let session = self.0;
        if !session.display_live() {
            return None;
        }
        let status = session.status().ok()?;
        if status.connection != Connection::Connected {
            return None;
        }
        let mut fence = Receiver::default();
        fence.bind(&session.source, Presentation::Studio);
        Some((
            status.identity,
            status.terminal?,
            session.debugger.clone(),
            fence,
        ))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Host ownership ending, NOT a Studio/Tray/Floating detach. Discard
        // late results; do not claim a worker already returned or quiesced.
        let _ = self.disconnect();
    }
}

#[cfg(test)]
mod tests;
