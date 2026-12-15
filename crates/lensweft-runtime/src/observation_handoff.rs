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
pub struct Handoff {
    origin: Binding,
    selected: Option<Surface>,
    pending: Option<Candidate>,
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

    /// The only selection change: compare the exact ticket, readiness and
    /// current delivery, then replace the old surface. On any failure the
    /// old selection remains and the host can abort or deliver fresh evidence.
    ///
    /// The shared Source borrow prevents its own exclusive record/retire
    /// operations during this check and swap. Time can still pass: render
    /// always rechecks the existing source cutoff and latest epoch.
    pub fn commit(&mut self, source: &Source, attachment: &Attachment) -> Result<(), Error> {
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
        let replacement = self.pending.take().ok_or(Error::StaleAttachment)?.surface;
        self.selected = Some(replacement);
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

    /// Lose a presentation attachment, not the execution source. Losing the
    /// selected surface cancels any pending transfer; recovery is explicit.
    pub fn disconnect(&mut self, attachment: &Attachment) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|surface| surface.matches(attachment))
        {
            self.selected = None;
            self.pending = None;
            true
        } else {
            self.abort(attachment)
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
