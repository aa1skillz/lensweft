//! Passive shared Wave K reader for Studio surfaces. No runtime endpoint,
//! desired presentation, execution clock or command authority travels here.
use lensweft_runtime::{
    debugger_observation::Snapshot,
    live_observation::{Receiver, View},
};
use std::{cell::RefCell, rc::Rc};

#[cfg(test)]
#[path = "wave_k_host.rs"]
mod host;

#[cfg(test)]
pub(crate) use host::{LabAttachment, LabSession};

#[derive(Clone)]
pub(crate) struct LabObservation(Rc<RefCell<AttachmentState>>);

#[derive(Default)]
struct AttachmentState {
    receiver: Receiver,
    debugger: Option<Rc<Snapshot>>,
}

impl LabObservation {
    /// Deliberately not a cached translated label: Receiver checks the
    /// original source epoch and fixed cutoff each time a surface renders.
    pub(crate) fn view(&self) -> View {
        self.0.borrow().receiver.view()
    }

    /// Sample the same attachment. A fresh packet and actual immutable host
    /// metadata were associated when accepted; no matching solely on wire pin.
    pub(crate) fn debugger(&self) -> (View, Option<Rc<Snapshot>>) {
        let state = self.0.borrow();
        let view = state.receiver.view();
        let snapshot = matches!(view, View::Observed(_))
            .then(|| state.debugger.clone())
            .flatten();
        (view, snapshot)
    }
}
