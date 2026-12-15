//! Opaque passive presentation ports issued by the private Runtime host.
//! No public launch, registration, authority mint or source constructor.
//!
//! The general read-model Source is not a trusted host capability and cannot
//! be promoted into this facade by downstream code.
//!
//! ```compile_fail
//! use lensweft_runtime::studio_evidence::Endpoint;
//! let _ = Endpoint::default();
//! ```
//!
//! ```compile_fail
//! use lensweft_runtime::{live_observation::{Presentation, Source}, studio_evidence::Endpoint};
//! fn forge(source: &Source) -> Endpoint { Endpoint::open(source, Presentation::Studio) }
//! ```
//!
//! ```compile_fail
//! use lensweft_runtime::studio_evidence::Packet;
//! fn forge(packet: Packet) { let _ = packet.delivery; }
//! ```
//!
//! ```compile_fail
//! use lensweft_runtime::studio_evidence::Endpoint;
//! fn stop(view: &mut Endpoint) { view.request_stop(); }
//! ```
//!
//! ```compile_fail
//! use lensweft_runtime::text_run_session::Host;
//! let _ = Host::default();
//! ```

use crate::{
    debugger_observation::{
        CompletedKind, Snapshot, Source as DebugSource, State, ValueAvailability,
    },
    live_observation::{Binding, Delivery, Presentation, Receiver, Source, Terminal, View},
    portable_text::Error as TextError,
    run_control::{Evidence, Terminal as OwnerTerminal, TerminalKind},
};
use lensweft_wait::WaitError;

/// Closed, adapter-observed reason. No affected binding, diagnostic string,
/// raw input, path, result data or owner control state is included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterRefusal {
    InvalidBinding,
    Unsupported,
    EmptyPattern,
    EmptyFilename,
    TooLarge,
    Occupied,
    StaleRevision,
    ObservedStop,
    Cancelled,
    TimedOut,
    Other,
}

impl AdapterRefusal {
    fn from_error(error: &TextError) -> Self {
        match error {
            TextError::InvalidBinding => Self::InvalidBinding,
            TextError::Unsupported => Self::Unsupported,
            TextError::EmptyPattern => Self::EmptyPattern,
            TextError::EmptyFilename => Self::EmptyFilename,
            TextError::TooLarge => Self::TooLarge,
            TextError::Occupied => Self::Occupied,
            TextError::StaleRevision => Self::StaleRevision,
            TextError::Wait(WaitError::Stopped) => Self::ObservedStop,
            TextError::Wait(WaitError::Cancelled) => Self::Cancelled,
            TextError::Wait(WaitError::TimedOut) => Self::TimedOut,
            _ => Self::Other,
        }
    }

    fn live_terminal(self) -> Terminal {
        match self {
            Self::StaleRevision => Terminal::StaleRevision,
            Self::ObservedStop => Terminal::ObservedStop,
            Self::Cancelled => Terminal::Cancelled,
            Self::TimedOut => Terminal::TimedOut,
            _ => Terminal::Refused,
        }
    }
}

/// Immutable readout for a scoped, post-owner result. No revision hash, step
/// IDs, action inputs, output Text or command handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Debugger {
    pub values: ValueAvailability,
    pub completed_steps: usize,
}

/// A point-in-time display value. Do not retain it beyond the next view check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub view: View,
    pub debugger: Option<Debugger>,
    refusal: Option<AdapterRefusal>,
}

#[derive(Clone, Copy)]
struct CommittedText {
    terminal: Terminal,
    debugger: Debugger,
    refusal: Option<AdapterRefusal>,
}

impl CommittedText {
    fn read(snapshot: &Snapshot) -> Option<Self> {
        if !matches!(snapshot.source(), DebugSource::PortableText { .. }) {
            return None;
        }
        let (terminal, refusal) = match (snapshot.state(), snapshot.value_availability()) {
            (State::TextCompleted, ValueAvailability::BoundText) if matches!(snapshot.history(), [step] if step.kind() == CompletedKind::BoundText) => {
                (Terminal::Completed, None)
            }
            (State::TextRefused(error), ValueAvailability::NotProduced)
                if snapshot.history().is_empty() =>
            {
                let refusal = AdapterRefusal::from_error(error);
                (refusal.live_terminal(), Some(refusal))
            }
            _ => return None,
        };
        Some(Self {
            terminal,
            debugger: Debugger {
                values: snapshot.value_availability(),
                completed_steps: snapshot.history().len(),
            },
            refusal,
        })
    }
}

pub(crate) fn historical_debugger(
    owner: OwnerTerminal,
    snapshot: &Snapshot,
) -> Option<(Debugger, Option<AdapterRefusal>)> {
    if owner.evidence != Evidence::Adapter {
        return None;
    }
    let committed = CommittedText::read(snapshot)?;
    let expected = match owner.kind {
        TerminalKind::Completed => Terminal::Completed,
        TerminalKind::ObservedStop => Terminal::ObservedStop,
        TerminalKind::Cancelled => Terminal::Cancelled,
        TerminalKind::TimedOut => Terminal::TimedOut,
        TerminalKind::Refused => Terminal::Refused,
        TerminalKind::StaleRevision => Terminal::StaleRevision,
    };
    (committed.terminal == expected).then_some((committed.debugger, committed.refusal))
}

impl Frame {
    /// A typed cause from the matching adapter fact, never from owner veto,
    /// absence of evidence, expired attachment or a request for Stop.
    pub fn adapter_refusal(&self) -> Option<AdapterRefusal> {
        self.refusal
    }

    pub(super) fn from_selected(view: View, committed: Option<&Snapshot>) -> Self {
        Self::from_match(view, committed.and_then(CommittedText::read))
    }

    fn from_match(view: View, committed: Option<CommittedText>) -> Self {
        let matching = committed.filter(|detail| {
            matches!(view, View::Observed(observed) if observed.terminal == Some(detail.terminal))
        });
        Self {
            view,
            debugger: matching.map(|detail| detail.debugger),
            refusal: matching.and_then(|detail| detail.refusal),
        }
    }
}

/// Asynchronous redacted receipt for one original attachment and snapshot.
/// Downstream code can carry it, not create it or read the enclosed binding.
pub struct Packet {
    delivery: Delivery,
    detail: Option<CommittedText>,
}

/// Passive reader for a single host-issued attachment. Moving this object
/// neither changes presentation authority nor starts/restarts anything.
pub struct Endpoint {
    receiver: Receiver,
    binding: Option<Binding>,
    detail: Option<CommittedText>,
}

impl Endpoint {
    // Only our parent module, the existing text_run_session host, can use the
    // low-level factory. Its public Source type is NOT accepted from downstream.
    pub(super) fn open(source: &Source, presentation: Presentation) -> Self {
        let mut receiver = Receiver::default();
        let binding = receiver.bind(source, presentation);
        Self {
            receiver,
            binding: Some(binding),
            detail: None,
        }
    }

    pub(super) fn capture(&self, source: &Source, committed: Option<&Snapshot>) -> Option<Packet> {
        Some(Packet {
            delivery: source.capture(self.binding.as_ref()?)?,
            detail: committed
                .filter(|snapshot| {
                    matches!(
                        snapshot.source(),
                        DebugSource::PortableText { selected_revision }
                            if selected_revision == source.identity().revision
                    )
                })
                .and_then(CommittedText::read),
        })
    }

    /// Accept only this attachment's current opaque receipt. A rejected one
    /// never clears or overwrites a newer accepted view.
    pub fn deliver(&mut self, packet: Packet) -> bool {
        if !self.receiver.deliver(packet.delivery) {
            return false;
        }
        self.detail = packet.detail;
        true
    }

    /// Rechecks attachment freshness on every read. Closed, retired or expired
    /// source state never releases cached debugger metadata.
    pub fn frame(&self) -> Frame {
        Frame::from_match(self.receiver.view(), self.detail)
    }

    /// Local close only. Not Stop, ack, disconnect of the runtime or a request
    /// to open another view. Reattachment requires a newly issued Endpoint.
    pub fn detach(&mut self) {
        self.receiver.detach();
        self.binding = None;
        self.detail = None;
    }
}
