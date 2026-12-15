//! Read-only vocabulary for a host-owned run. No connector, grant, or dispatch
//! is installed here. These diagnostic values do not issue control requests.
use std::num::NonZeroU64;

/// Process-local identity. A digest alone does not identify a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunIdentity {
    pub run: NonZeroU64,
    pub attempt: NonZeroU64,
    pub revision: [u8; 32],
}

/// A request is not acceptance, and acceptance does not prove quiescence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopProgress {
    Unrequested,
    Requested,
    Accepted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Connected,
    /// No live authority. An absent terminal remains unreported, not stopped.
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalKind {
    Completed,
    ObservedStop,
    Cancelled,
    TimedOut,
    Refused,
    StaleRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// The trusted adapter reported its own outcome.
    Adapter,
    /// The owner rejected publication before assigning the candidate.
    OwnerGate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    pub kind: TerminalKind,
    pub evidence: Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub identity: RunIdentity,
    pub connection: Connection,
    pub stop: StopProgress,
    pub terminal: Option<Terminal>,
}

// Deliberately no installed production owner or command surface.
#[allow(
    dead_code,
    reason = "internal host primitive awaiting explicit host integration"
)]
pub(crate) mod host;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod controller_link_test;

#[cfg(test)]
mod wave_l_independent_qa;

#[cfg(test)]
mod studio_interface_qa;
