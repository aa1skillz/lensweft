//! Passive surface selection for one already-authorized observation source.
//!
//! The host serializes this coordinator's mutations. A candidate can prepare
//! its surface but cannot display evidence until readiness and a current
//! delivery are verified and the selected attachment is swapped. None of this
//! changes the source, run, display cutoff, or execution/Stop authority.
#![forbid(unsafe_code)]

use crate::live_observation::{Binding, Delivery, Presentation, Receiver, Source, View};

/// An opaque attachment to one surface, not a control or execution handle.
#[derive(Clone)]
pub struct Attachment {
    binding: Binding,
    presentation: Presentation,
}

impl Attachment {
    /// Use only with the same trusted source to capture its current delivery.
    /// The binding does not expose the facts by itself.
    pub fn binding(&self) -> &Binding {
        &self.binding
    }

    pub fn presentation(&self) -> Presentation {
        self.presentation
    }
}

/// Read just before rendering. Do not cache the enclosed view after a handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    Detached,
    /// The target is being prepared, and no run facts are rendered there.
    Staged,
    Selected(View),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DifferentSource,
    SourceUnavailable,
    AnotherTargetPending,
    AlreadySelected,
    StaleAttachment,
    AwaitingReady,
    AwaitingObservation,
    RecoveryAttestationRequired,
    NotRecovering,
}

/// Outcome of a trusted loss callback for the selected presentation.
/// None of these outcomes certifies that a native surface is reachable.
#[must_use = "the loss can leave the run without a selected presentation"]
pub enum Recovery {
    /// The callback names a retired attachment or a target that was never
    /// selected. The current selection and any pending target are unchanged.
    IgnoredStale,
    /// The selected presentation was lost. No fallback was requested, or the
    /// specified Source could not prepare one. There is no selected surface.
    NoSurface { reason: Option<Error> },
    /// A fresh ticket only. A fallback stays hidden until it has its own
    /// readiness, current observation and successful commit.
    Preparing(Attachment),
}

struct Surface {
    attachment: Attachment,
    receiver: Receiver,
}

impl Surface {
    fn new(source: &Source, presentation: Presentation) -> Self {
        let mut receiver = Receiver::default();
        let attachment = Attachment {
            binding: receiver.bind(source, presentation),
            presentation,
        };
        Self {
            attachment,
            receiver,
        }
    }

    fn matches(&self, offered: &Attachment) -> bool {
        self.attachment.binding.same_attachment(&offered.binding)
    }
}

struct Candidate {
    surface: Surface,
    ready: bool,
}

/// A single owner for one source and at most one selected and one pending
/// attachment. Old attachments and callbacks cannot regain selection.
///
/// The final mounted-replacement path is internal to the trusted Runtime
/// coordinator, not a renderer's authority:
/// ```compile_fail,E0624
/// use lensweft_runtime::{
///     live_observation::Source,
///     observation_handoff::{Attachment, Handoff},
/// };
/// fn not_a_mounted_coordinator(
///     handoff: &mut Handoff,
///     source: &Source,
///     incumbent: &Attachment,
///     candidate: &Attachment,
/// ) {
///     let _ = handoff.commit_mounted_replacement(source, incumbent, candidate, |_| true);
/// }
/// ```
pub struct Handoff {
    origin: Binding,
    selected: Option<Surface>,
    pending: Option<Candidate>,
    // Entered only by the explicit trusted selected-loss path. A failed
    // fallback must not allow a later ordinary prepare/commit to bypass it.
    recovering: bool,
}

impl Handoff {
    /// Start with no selected surface. The initial selection uses the same
    /// prepare, ready and commit protocol as a subsequent handoff.
    pub fn new(source: &Source) -> Self {
        let origin = Receiver::default().bind(source, Presentation::Studio);
        Self {
            origin,
            selected: None,
            pending: None,
            recovering: false,
        }
    }

    /// Allocate a fresh attachment, without affecting the old selection.
    pub fn prepare(
        &mut self,
        source: &Source,
        presentation: Presentation,
    ) -> Result<Attachment, Error> {
        if !source.owns_binding(&self.origin) {
            return Err(Error::DifferentSource);
        }
        if self.pending.is_some() {
            return Err(Error::AnotherTargetPending);
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|surface| surface.attachment.presentation == presentation)
        {
            return Err(Error::AlreadySelected);
        }
        let surface = Surface::new(source, presentation);
        if surface.receiver.view() != View::Awaiting {
            return Err(Error::SourceUnavailable);
        }
        let attachment = surface.attachment.clone();
        self.pending = Some(Candidate {
            surface,
            ready: false,
        });
        Ok(attachment)
    }

    /// Acknowledge only that the target surface itself is prepared. This is
    /// not an execution ACK and does not make it selected or render evidence.
    pub fn ready(&mut self, attachment: &Attachment) -> Result<(), Error> {
        let pending = self
            .pending
            .as_mut()
            .filter(|p| p.surface.matches(attachment))
            .ok_or(Error::StaleAttachment)?;
        if !matches!(
            pending.surface.receiver.view(),
            View::Awaiting | View::Observed(_)
        ) {
            return Err(Error::SourceUnavailable);
        }
        pending.ready = true;
        Ok(())
    }

    /// Deliver through the existing K exact source/attachment/epoch gate.
    /// A receipt for the candidate remains hidden until commit succeeds.
    pub fn deliver(&mut self, attachment: &Attachment, delivery: Delivery) -> bool {
        if let Some(surface) = self.selected.as_mut().filter(|s| s.matches(attachment)) {
            return surface.receiver.deliver(delivery);
        }
        self.pending
            .as_mut()
            .filter(|p| p.surface.matches(attachment))
            .is_some_and(|p| p.surface.receiver.deliver(delivery))
    }

    /// Ordinary handoff: compare the exact ticket, readiness and
    /// current delivery, then replace the old surface. On any failure the
    /// old selection remains and the host can abort or deliver fresh evidence.
    ///
    /// The shared Source borrow prevents its own exclusive record/retire
    /// operations during this check and swap. Time can still pass: render
    /// always rechecks the existing source cutoff and latest epoch.
    pub fn commit(&mut self, source: &Source, attachment: &Attachment) -> Result<(), Error> {
        self.check_candidate(source, attachment)?;
        if self.recovering {
            return Err(Error::RecoveryAttestationRequired);
        }
        self.select_candidate()
    }

    /// Replace the exact incumbent only after a fresh attestation of the
    /// exact prepared target and a second current-source check. No readiness
    /// cached by `ready` is by itself evidence of a mounted replacement.
    ///
    /// The trusted app supplies a synchronous, non-mutating mount check.
    /// False leaves the incumbent and candidate in place; abandoning the
    /// latter is explicit. Neither successful commit nor a false check is
    /// proof of ongoing native reachability or permission to command.
    /// Initial selection and actual selected-loss recovery keep their own
    /// contracts; this is not an alternative path around either of them.
    pub(crate) fn commit_mounted_replacement(
        &mut self,
        source: &Source,
        incumbent: &Attachment,
        candidate: &Attachment,
        attest_mounted: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), Error> {
        self.check_candidate(source, candidate)?;
        if self.recovering {
            return Err(Error::RecoveryAttestationRequired);
        }
        if !self.selected.as_ref().is_some_and(|s| s.matches(incumbent)) {
            return Err(Error::StaleAttachment);
        }
        if !attest_mounted(candidate) {
            return Err(Error::AwaitingReady);
        }
        self.check_candidate(source, candidate)?;
        self.select_candidate()
    }

    /// Finish an explicit recovery with a fresh readiness check for the exact
    /// fallback ticket. The serialized host supplies an immediate check of its
    /// current presentation state, not a cached Ready bit, a renderer command,
    /// or a potentially blocking OS operation. It is not a native liveness
    /// guarantee after the check returns. False never selects the fallback.
    ///
    /// Require the current receipt both before and after attestation, so a
    /// cutoff crossed during the callback cannot leave a selected fallback.
    pub fn commit_recovery(
        &mut self,
        source: &Source,
        attachment: &Attachment,
        attest_ready: impl FnOnce(&Attachment) -> bool,
    ) -> Result<(), Error> {
        if !self.recovering {
            return Err(Error::NotRecovering);
        }
        self.check_candidate(source, attachment)?;
        if !attest_ready(attachment) {
            return Err(Error::AwaitingReady);
        }
        self.check_candidate(source, attachment)?;
        self.select_candidate()
    }

    fn check_candidate(&self, source: &Source, attachment: &Attachment) -> Result<(), Error> {
        if !source.owns_binding(&self.origin) {
            return Err(Error::DifferentSource);
        }
        let pending = self
            .pending
            .as_ref()
            .filter(|p| p.surface.matches(attachment))
            .ok_or(Error::StaleAttachment)?;
        let observation = pending.surface.receiver.view();
        if !matches!(observation, View::Awaiting | View::Observed(_)) {
            return Err(Error::SourceUnavailable);
        }
        if !pending.ready {
            return Err(Error::AwaitingReady);
        }
        if !matches!(observation, View::Observed(_)) {
            return Err(Error::AwaitingObservation);
        }
        Ok(())
    }

    fn select_candidate(&mut self) -> Result<(), Error> {
        let replacement = self.pending.take().ok_or(Error::StaleAttachment)?.surface;
        self.selected = Some(replacement);
        self.recovering = false;
        Ok(())
    }

    /// Abandon exactly this candidate. Never detach a valid prior surface.
    pub fn abort(&mut self, attachment: &Attachment) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.surface.matches(attachment))
        {
            self.pending = None;
            true
        } else {
            false
        }
    }

    fn lose_selected(&mut self, attachment: &Attachment) -> bool {
        if !self
            .selected
            .as_ref()
            .is_some_and(|surface| surface.matches(attachment))
        {
            return false;
        }
        self.selected = None;
        self.pending = None;
        true
    }

    /// Lose a presentation attachment, not the execution source. Losing the
    /// selected surface cancels any pending transfer; recovery is explicit.
    pub fn disconnect(&mut self, attachment: &Attachment) -> bool {
        self.lose_selected(attachment) || self.abort(attachment)
    }

    /// Process actual selected-surface loss and optionally prepare one
    /// host-chosen replacement from the original Source. Call only for a
    /// trusted presentation-loss event, never because data are Awaiting or
    /// Expired. Use disconnect/abort for loss of an unselected target.
    ///
    /// The exact lost ticket, and any transfer from it, are retired even if
    /// fallback preparation fails. A replacement may use the same
    /// presentation, but cannot reuse its former attachment, readiness or
    /// receipt. Finish using commit_recovery even after aborting an unusable
    /// target and preparing a different one. There is no automatic rollback,
    /// re-execution, acknowledgment, or change of run authority.
    pub fn recover_selected_loss(
        &mut self,
        lost: &Attachment,
        fallback: Option<(&Source, Presentation)>,
    ) -> Recovery {
        if !self.lose_selected(lost) {
            return Recovery::IgnoredStale;
        }
        self.recovering = true;
        let Some((source, presentation)) = fallback else {
            return Recovery::NoSurface { reason: None };
        };
        match self.prepare(source, presentation) {
            Ok(ticket) => Recovery::Preparing(ticket),
            Err(error) => Recovery::NoSurface {
                reason: Some(error),
            },
        }
    }

    /// Only the selected surface receives run facts. Disconnected, expired
    /// and revoked source statuses still come from K, never from a UI guess.
    pub fn view(&self, attachment: &Attachment) -> Present {
        if let Some(surface) = self.selected.as_ref().filter(|s| s.matches(attachment)) {
            return Present::Selected(surface.receiver.view());
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.surface.matches(attachment))
        {
            return Present::Staged;
        }
        Present::Detached
    }
}
