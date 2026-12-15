//! Inactive, in-process delivery for a trusted host's existing run observation.
//!
//! All presentations consume the same read-only facts. The caller retains run
//! rights, identity validation, the action deadline and the original source
//! of evidence. There is no lookup, grant, execution, IO or command API here.
//! A View is a point-in-time render value, not permission to cache past detach.
#![forbid(unsafe_code)]

use lensweft_wait::Deadline;
use std::{
    num::NonZeroU64,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

/// Host metadata; not part of the renderer's View or a grant. Equal metadata
/// never makes different Source instances interchangeable.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RunIdentity {
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub revision: [u8; 32],
}

impl RunIdentity {
    pub const fn new(run: NonZeroU64, attempt: NonZeroU64, revision: [u8; 32]) -> Self {
        Self {
            run,
            attempt,
            revision,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRequest {
    Unobserved,
    Requested,
    /// The existing control owner accepted the request, not a worker ACK.
    Accepted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    Completed,
    /// The scoped operation itself returned Stop. Not a run-wide ACK.
    ObservedStop,
    Cancelled,
    TimedOut,
    Refused,
    StaleRevision,
    /// The local owner's final gate withheld publication. This does not
    /// mean the adapter observed Stop or that a worker is quiescent.
    PublicationWithheld(Withheld),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Withheld {
    StopAccepted,
    Cancelled,
    TimedOut,
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlProjectionError {
    DifferentInvocation,
    InvalidEvidence,
    Record(RecordError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// No effect verdict. Neither confirmed nor absent.
    Unreported,
    /// Explicitly reported by an authorized host, never inferred from silence.
    Unknown,
}

/// Cumulative facts for one selected operation on one attempt.
/// No renderer strings, raw values, timing, identity or progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub stop: StopRequest,
    /// None is no return observed, not "Running".
    pub terminal: Option<Terminal>,
    pub effect: Effect,
}

impl Observation {
    fn contains(self, earlier: Self) -> bool {
        (earlier.stop == StopRequest::Unobserved
            || self.stop == earlier.stop
            || (earlier.stop == StopRequest::Requested && self.stop == StopRequest::Accepted))
            && (earlier.terminal.is_none() || self.terminal == earlier.terminal)
            && (earlier.effect == Effect::Unreported || self.effect == earlier.effect)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retirement {
    Disconnected,
    Revoked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordError {
    Unavailable,
    /// An existing request, terminal result or unknown effect cannot be undone
    /// by an observation. Resolution is not provided by this read-only API.
    Contradicts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Studio,
    Floating,
    Tray,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Detached,
    Awaiting,
    Observed(Observation),
    Disconnected,
    Revoked,
    Expired,
}

const DISCONNECTED: u64 = 0;
const REVOKED: u64 = u64::MAX;

struct Epoch {
    number: AtomicU64,
    display_until: Deadline,
}

impl Epoch {
    // Acquire pairs with the owner's Release publication/retirement. An old
    // packet stops being current once the owner advances the number.
    fn current(&self) -> Result<u64, View> {
        match self.number.load(Ordering::Acquire) {
            DISCONNECTED => Err(View::Disconnected),
            REVOKED => Err(View::Revoked),
            _ if self.display_until.remaining().is_zero() => Err(View::Expired),
            number => Ok(number),
        }
    }
}

/// Single trusted host owner for one already authorized selection. Keep it
/// with the admitted invocation. A renderer must not own or reconstruct one.
pub struct Source {
    identity: RunIdentity,
    epoch: Arc<Epoch>,
    latest: Option<Observation>,
}

/// Safe to hand to observation readers, not an execution/control handle.
/// Opaque, and valid only for its original source and presentation attachment.
#[derive(Clone)]
pub struct Binding {
    epoch: Arc<Epoch>,
    attachment: Arc<()>,
    presentation: Presentation,
}

/// A redacted, opaque delivery. Replayed or out-of-date deliveries are ignored.
#[derive(Clone)]
pub struct Delivery {
    binding: Binding,
    number: u64,
    observation: Observation,
}

#[derive(Default)]
pub struct Receiver {
    binding: Option<Binding>,
    latest: Option<Delivery>,
}

impl Binding {
    pub(crate) fn same_attachment(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.attachment, &other.attachment)
    }
}

impl Source {
    pub(crate) fn owns_binding(&self, binding: &Binding) -> bool {
        Arc::ptr_eq(&self.epoch, &binding.epoch)
    }

    /// A fixed display cutoff, distinct from the invocation's execution
    /// deadline. Construction does not itself authorize or start anything.
    pub fn new(identity: RunIdentity, display_until: Deadline) -> Self {
        Self {
            identity,
            epoch: Arc::new(Epoch {
                number: AtomicU64::new(1),
                display_until,
            }),
            latest: None,
        }
    }

    pub fn identity(&self) -> RunIdentity {
        self.identity
    }

    /// Consume only the source owner's already-validated evidence for this
    /// invocation. Do not route a raw result by UI selection or display ID.
    /// Identical snapshots are idempotent. Recording never renews the cutoff.
    pub fn record(&mut self, observation: Observation) -> Result<(), RecordError> {
        let number = self.epoch.current().map_err(|_| RecordError::Unavailable)?;
        if let Some(earlier) = self.latest {
            if !observation.contains(earlier) {
                return Err(RecordError::Contradicts);
            }
            if earlier == observation {
                return Ok(());
            }
        }
        let Some(next) = number.checked_add(1).filter(|&next| next != REVOKED) else {
            self.retire(Retirement::Disconnected);
            return Err(RecordError::Unavailable);
        };
        self.latest = Some(observation);
        self.epoch.number.store(next, Ordering::Release);
        Ok(())
    }

    /// Project the trusted host's existing immutable status, not a command.
    /// The host must preserve provenance; a renderer must not own this Source.
    /// Prefer this committed owner outcome to an earlier staged leaf result.
    /// This projection leaves the previously reported effect fact untouched.
    pub fn record_control_status(
        &mut self,
        status: crate::run_control::Status,
    ) -> Result<(), ControlProjectionError> {
        use crate::run_control::{Connection, Evidence, StopProgress, TerminalKind};
        let id = status.identity;
        if self.identity != RunIdentity::new(id.run, id.attempt, id.revision) {
            return Err(ControlProjectionError::DifferentInvocation);
        }
        if status.connection == Connection::Disconnected {
            self.retire(Retirement::Disconnected);
            return Ok(());
        }
        let stop = match status.stop {
            StopProgress::Unrequested => StopRequest::Unobserved,
            StopProgress::Requested => StopRequest::Requested,
            StopProgress::Accepted => StopRequest::Accepted,
        };
        let terminal = match status.terminal {
            None => None,
            Some(done) => Some(match (done.evidence, done.kind) {
                (Evidence::Adapter, TerminalKind::Completed) => Terminal::Completed,
                (Evidence::Adapter, TerminalKind::ObservedStop)
                    if stop == StopRequest::Accepted =>
                {
                    Terminal::ObservedStop
                }
                (Evidence::Adapter, TerminalKind::Cancelled) => Terminal::Cancelled,
                (Evidence::Adapter, TerminalKind::TimedOut) => Terminal::TimedOut,
                (Evidence::Adapter, TerminalKind::Refused) => Terminal::Refused,
                (Evidence::Adapter, TerminalKind::StaleRevision) => Terminal::StaleRevision,
                (Evidence::OwnerGate, TerminalKind::ObservedStop)
                    if stop == StopRequest::Accepted =>
                {
                    Terminal::PublicationWithheld(Withheld::StopAccepted)
                }
                (Evidence::OwnerGate, TerminalKind::Cancelled) => {
                    Terminal::PublicationWithheld(Withheld::Cancelled)
                }
                (Evidence::OwnerGate, TerminalKind::TimedOut) => {
                    Terminal::PublicationWithheld(Withheld::TimedOut)
                }
                (Evidence::OwnerGate, TerminalKind::Refused) => {
                    Terminal::PublicationWithheld(Withheld::Refused)
                }
                _ => return Err(ControlProjectionError::InvalidEvidence),
            }),
        };
        self.record(Observation {
            stop,
            terminal,
            effect: self
                .latest
                .map_or(Effect::Unreported, |previous| previous.effect),
        })
        .map_err(ControlProjectionError::Record)
    }

    /// Capture the latest cumulative snapshot, not a replayable event log.
    pub fn capture(&self, binding: &Binding) -> Option<Delivery> {
        if !Arc::ptr_eq(&self.epoch, &binding.epoch) {
            return None;
        }
        Some(Delivery {
            binding: binding.clone(),
            number: self.epoch.current().ok()?,
            observation: self.latest?,
        })
    }

    /// Sticky. A replacement requires a new source from the trusted owner.
    pub fn retire(&mut self, reason: Retirement) {
        if self.epoch.current().is_ok() {
            self.epoch.number.store(
                match reason {
                    Retirement::Disconnected => DISCONNECTED,
                    Retirement::Revoked => REVOKED,
                },
                Ordering::Release,
            );
        }
        self.latest = None;
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.retire(Retirement::Disconnected);
    }
}

impl Receiver {
    /// Rebinding the same presentation/source is idempotent. Changing
    /// presentation or source gives a new attachment, not a new invocation.
    pub fn bind(&mut self, source: &Source, presentation: Presentation) -> Binding {
        if let Some(binding) = &self.binding {
            if Arc::ptr_eq(&binding.epoch, &source.epoch) && binding.presentation == presentation {
                return binding.clone();
            }
        }
        let binding = Binding {
            epoch: source.epoch.clone(),
            attachment: Arc::new(()),
            presentation,
        };
        self.binding = Some(binding.clone());
        self.latest = None;
        binding
    }

    pub fn detach(&mut self) {
        self.binding = None;
        self.latest = None;
    }

    /// Accept only the current source, attachment and published version. On
    /// rejection leave the selected view intact; never clear newer evidence.
    pub fn deliver(&mut self, delivery: Delivery) -> bool {
        let Some(binding) = &self.binding else {
            return false;
        };
        if !Arc::ptr_eq(&binding.attachment, &delivery.binding.attachment)
            || !Arc::ptr_eq(&binding.epoch, &delivery.binding.epoch)
            || binding.epoch.current() != Ok(delivery.number)
            || self
                .latest
                .as_ref()
                .is_some_and(|old| old.number >= delivery.number)
        {
            return false;
        }
        self.latest = Some(delivery);
        true
    }

    /// Read at presentation time. Even a previously delivered snapshot is no
    /// longer visible once superseded, expired, disconnected or revoked.
    /// Consumers must not retain a copy as if it were still current.
    pub fn view(&self) -> View {
        let Some(binding) = &self.binding else {
            return View::Detached;
        };
        let number = match binding.epoch.current() {
            Ok(number) => number,
            Err(hidden) => return hidden,
        };
        match &self.latest {
            Some(delivery) if delivery.number == number => View::Observed(delivery.observation),
            _ => View::Awaiting,
        }
    }
}
