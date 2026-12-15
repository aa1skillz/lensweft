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
    debugger_observation::{Snapshot, ValueAvailability},
    live_observation::{Binding, Delivery, Presentation, Receiver, Source, View},
};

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
}

impl Debugger {
    pub(super) fn from_committed(snapshot: &Snapshot) -> Self {
        Self {
            values: snapshot.value_availability(),
            completed_steps: snapshot.history().len(),
        }
    }
}

impl Frame {
    pub(super) fn from_selected(view: View, committed: Option<&Snapshot>) -> Self {
        let debugger = if matches!(view, View::Observed(_)) {
            committed.map(Debugger::from_committed)
        } else {
            None
        };
        Self { view, debugger }
    }
}

/// Asynchronous redacted receipt for one original attachment and snapshot.
/// Downstream code can carry it, not create it or read the enclosed binding.
pub struct Packet {
    delivery: Delivery,
    debugger: Option<Debugger>,
}

/// Passive reader for a single host-issued attachment. Moving this object
/// neither changes presentation authority nor starts/restarts anything.
pub struct Endpoint {
    receiver: Receiver,
    binding: Option<Binding>,
    debugger: Option<Debugger>,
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
            debugger: None,
        }
    }

    pub(super) fn capture(&self, source: &Source, committed: Option<&Snapshot>) -> Option<Packet> {
        Some(Packet {
            delivery: source.capture(self.binding.as_ref()?)?,
            debugger: committed.map(Debugger::from_committed),
        })
    }

    /// Accept only this attachment's current opaque receipt. A rejected one
    /// never clears or overwrites a newer accepted view.
    pub fn deliver(&mut self, packet: Packet) -> bool {
        if !self.receiver.deliver(packet.delivery) {
            return false;
        }
        self.debugger = packet.debugger;
        true
    }

    /// Rechecks attachment freshness on every read. Closed, retired or expired
    /// source state never releases cached debugger metadata.
    pub fn frame(&self) -> Frame {
        let view = self.receiver.view();
        let debugger = if matches!(view, View::Observed(_)) {
            self.debugger
        } else {
            None
        };
        Frame { view, debugger }
    }

    /// Local close only. Not Stop, ack, disconnect of the runtime or a request
    /// to open another view. Reattachment requires a newly issued Endpoint.
    pub fn detach(&mut self) {
        self.receiver.detach();
        self.binding = None;
        self.debugger = None;
    }
}
