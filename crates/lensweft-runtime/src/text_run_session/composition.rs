//! A trusted, already-admitted portable Text invocation and its passive
//! presentations. Nothing here prepares input, mints authority, selects a
//! workflow, starts a worker, or re-executes on a window callback.
#![forbid(unsafe_code)]
use super::{Session, Staged};
use crate::{
    live_observation::{Presentation, View},
    observation_handoff::{Attachment, Error as HandoffError, Handoff, Recovery},
    run_control::{
        host::{Denied, StopRequest},
        Connection, Status, Terminal,
    },
    studio_evidence::Frame,
    terminal_history::{HistoryView, TerminalHistory},
};

pub(crate) struct Composition {
    session: Session,
    handoff: Handoff,
    selected: Option<Attachment>,
    surface_recovery: Option<Attachment>,
    last_stop_request: Option<Attachment>,
    history: TerminalHistory,
}

/// Owner request plus its exact mounted-source attachment. Not Clone and
/// never rendered. Acceptance after source/view loss is refused even for
/// identical workflow bytes or a fresh attachment of the same kind.
pub(crate) struct PendingStop {
    attachment: Attachment,
    request: StopRequest,
}

/// Trusted application continuation for one exact selected-surface loss. It
/// cannot issue a command, start work, renew a deadline, or certify reachability.
/// A failed mount does not consume it; selection or disconnection does.
pub(crate) struct SurfaceRecovery {
    lost: Attachment,
}

impl Composition {
    /// Move the existing owner into the trusted application coordinator.
    /// The separate private Host::begin is the only entry that yields Session
    /// and one Work; bytes, hashes or renderer facts cannot construct this.
    pub(crate) fn from_admitted(session: Session) -> Self {
        let handoff = Handoff::new(session.source());
        let mut host = Self {
            session,
            handoff,
            selected: None,
            surface_recovery: None,
            last_stop_request: None,
            history: TerminalHistory::default(),
        };
        host.capture_terminal();
        host
    }

    pub(crate) fn prepare(
        &mut self,
        presentation: Presentation,
    ) -> Result<Attachment, HandoffError> {
        self.handoff.prepare(self.session.source(), presentation)
    }

    /// Only the app coordinator can attest that this exact surface is ready.
    /// A sampled Frame is not a readiness signal or native control authority.
    pub(crate) fn ready(&mut self, attachment: &Attachment) -> Result<(), HandoffError> {
        self.handoff.ready(attachment)
    }

    pub(crate) fn refresh(&mut self, attachment: &Attachment) -> bool {
        self.session
            .source()
            .capture(attachment.binding())
            .is_some_and(|packet| self.handoff.deliver(attachment, packet))
    }

    pub(crate) fn commit(&mut self, attachment: &Attachment) -> Result<(), HandoffError> {
        self.handoff.commit(self.session.source(), attachment)?;
        self.selected = Some(attachment.clone());
        self.surface_recovery = None;
        Ok(())
    }

    /// Host-only ordinary switch. Do not retire an incumbent based on old
    /// layout readiness or merely because a candidate has a current receipt.
    /// This does not issue a command or certify future reachability.
    pub(crate) fn commit_mounted_replacement(
        &mut self,
        incumbent: &Attachment,
        candidate: &Attachment,
        attest_mounted: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), HandoffError> {
        self.handoff.commit_mounted_replacement(
            self.session.source(),
            incumbent,
            candidate,
            attest_mounted,
        )?;
        self.selected = Some(candidate.clone());
        self.surface_recovery = None;
        Ok(())
    }

    pub(crate) fn abort(&mut self, attachment: &Attachment) -> bool {
        self.handoff.abort(attachment)
    }

    pub(crate) fn recover_selected_loss(
        &mut self,
        lost: &Attachment,
        fallback: Option<Presentation>,
    ) -> Recovery {
        let result = self
            .session
            .recover_selected_loss(&mut self.handoff, lost, fallback);
        if !matches!(result, Recovery::IgnoredStale) {
            self.selected = None;
            self.surface_recovery = None;
        }
        result
    }

    pub(crate) fn commit_recovery(
        &mut self,
        attachment: &Attachment,
        attest: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), HandoffError> {
        self.handoff
            .commit_recovery(self.session.source(), attachment, attest)?;
        self.selected = Some(attachment.clone());
        self.surface_recovery = None;
        Ok(())
    }

    /// Process a trusted actual loss, not an Awaiting/expired observation.
    /// The old selection and its pending transfer both retire. Keep the
    /// continuation in the app coordinator, not the dropped window or renderer.
    pub(crate) fn retire_surface(&mut self, lost: &Attachment) -> Option<SurfaceRecovery> {
        match self.recover_selected_loss(lost, None) {
            Recovery::NoSurface { reason: None } => {
                self.surface_recovery = Some(lost.clone());
                Some(SurfaceRecovery { lost: lost.clone() })
            }
            _ => None,
        }
    }

    /// Explicitly try a newly mounted surface with the original same-owner
    /// source and display cutoff. The existing, separate action deadline does
    /// not change. Final attestation is a synchronous, non-panicking check of
    /// the app's current mount/install for this exact candidate, not a cached
    /// readiness promise. This does not retry execution or guarantee ongoing
    /// reachability. Keep the explicit recovery available if the check fails,
    /// without retaining the failed candidate or any port.
    pub(crate) fn restore_surface(
        &mut self,
        recovery: &SurfaceRecovery,
        presentation: Presentation,
        attest_mounted: impl FnOnce(&Attachment) -> bool,
    ) -> Result<Attachment, HandoffError> {
        if !self
            .surface_recovery
            .as_ref()
            .is_some_and(|lost| lost.binding().same_attachment(recovery.lost.binding()))
        {
            return Err(HandoffError::StaleAttachment);
        }
        let candidate = self.prepare(presentation)?;
        let restored = (|| {
            self.ready(&candidate)?;
            if !self.refresh(&candidate) {
                return Err(HandoffError::AwaitingObservation);
            }
            self.commit_recovery(&candidate, attest_mounted)
        })();
        if let Err(error) = restored {
            self.abort(&candidate);
            return Err(error);
        }
        Ok(candidate)
    }

    /// The trusted coordinator can obtain the Source's latest cumulative
    /// receipt for the exact already-selected attachment after an epoch change.
    /// Neither a pending, lost nor foreign route is selected/refreshed here.
    /// A fresh read is not proof of mounting or a request to Stop.
    pub(crate) fn resample_selected(&mut self, attachment: &Attachment) -> Option<Frame> {
        if !self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.binding().same_attachment(attachment.binding()))
        {
            return None;
        }
        self.refresh(attachment);
        self.selected_frame(attachment)
    }

    /// One current redacted sample only. No Source, Worker or owned history
    /// leaves the trusted side. Do not cache for rendering after retirement.
    pub(crate) fn selected_frame(&self, attachment: &Attachment) -> Option<Frame> {
        self.session.selected_frame(&self.handoff, attachment)
    }

    pub(crate) fn history(&self, attachment: &Attachment) -> Option<HistoryView<'_>> {
        self.has_current_frame(attachment)
            .then(|| self.history.view())
    }

    pub(crate) fn status(&self) -> Result<Status, Denied> {
        self.session.status()
    }

    /// Trusted one-producer readback only. A finished/unused permit is not
    /// a worker ACK, terminal result, nor permission to render one.
    pub(crate) fn producer_quiesced(&self) -> Result<bool, Denied> {
        self.session.producer_quiesced()
    }

    fn has_current_frame(&self, attachment: &Attachment) -> bool {
        matches!(self.selected_frame(attachment), Some(frame) if matches!(frame.view, View::Observed(_)))
    }

    pub(crate) fn can_request_stop(&self, attachment: &Attachment) -> bool {
        self.has_current_frame(attachment)
            && !self.already_requested_here(attachment)
            && self
                .session
                .owner
                .can_request_stop_live(self.session.identity, true)
    }

    fn already_requested_here(&self, attachment: &Attachment) -> bool {
        self.last_stop_request
            .as_ref()
            .is_some_and(|prior| prior.binding().same_attachment(attachment.binding()))
    }

    fn attest_current(
        &self,
        attachment: &Attachment,
        attest: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), Denied> {
        if !self.has_current_frame(attachment)
            || !attest(attachment)
            || !self.has_current_frame(attachment)
        {
            return Err(Denied::Stale);
        }
        Ok(())
    }

    /// Record intent only after both the current source receipt and an exact
    /// app-owned mounted-surface attestation. The owner lock checks the
    /// original deadline again before recording it. This is not an ACK.
    pub(crate) fn request_stop(
        &mut self,
        attachment: &Attachment,
        attest: impl FnOnce(&Attachment) -> bool,
    ) -> Result<PendingStop, Denied> {
        self.attest_current(attachment, attest)?;
        if self.already_requested_here(attachment) {
            return Err(Denied::Busy);
        }
        let request = self
            .session
            .owner
            .request_stop_live(self.session.identity)?;
        // The same owner intent may be re-attested by a distinct current
        // surface after loss. Never transfer or auto-accept the old token.
        self.last_stop_request = Some(attachment.clone());
        self.refresh_control();
        Ok(PendingStop {
            attachment: attachment.clone(),
            request,
        })
    }

    /// Accept only for that same still-selected mounted ticket. Acceptance
    /// latches the original owner's request, not a return or publication.
    pub(crate) fn accept_stop(
        &mut self,
        pending: PendingStop,
        attest: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), Denied> {
        self.attest_current(&pending.attachment, attest)?;
        self.session.owner.accept_stop_live(pending.request)?;
        self.refresh_control();
        Ok(())
    }

    fn refresh_control(&mut self) {
        self.session.refresh_observations();
        self.refresh_selected();
    }

    fn refresh_selected(&mut self) {
        if let Some(selected) = self.selected.clone() {
            self.refresh(&selected);
        }
    }

    /// Only the pre-existing owner can accept the surviving staged return.
    /// Stale, expired or absent views cannot create or veto a terminal fact.
    pub(crate) fn finish(&mut self, staged: Staged) -> Result<Terminal, Denied> {
        let terminal = self.session.finish(staged)?;
        self.capture_terminal();
        self.refresh_selected();
        Ok(terminal)
    }

    fn capture_terminal(&mut self) {
        let Ok(status) = self.session.status() else {
            return;
        };
        if status.connection == Connection::Connected {
            if let Some(fact) = self.session.take_terminal_fact() {
                self.history.capture(status.identity, fact);
            }
        }
    }

    pub(crate) fn disconnect(&mut self) -> Result<(), Denied> {
        self.surface_recovery = None;
        let stopped = self.session.disconnect();
        if let Some(selected) = self.selected.take() {
            self.handoff.disconnect(&selected);
        }
        self.history.prune();
        stopped
    }
}

mod local_health;

#[cfg(test)]
mod tests;
