//! Passive shared Wave K reader for Studio surfaces. No runtime endpoint,
//! desired presentation, execution clock or command authority travels here.
use lensweft_runtime::{
    debugger_observation::Snapshot,
    live_observation::{Receiver, View},
};
use std::{cell::RefCell, rc::Rc, time::Duration};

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
    adapter_elapsed: Option<Duration>,
    #[cfg(test)]
    selected: Option<host::Selected>,
    #[cfg(test)]
    staged: bool,
}

impl AttachmentState {
    fn view(&self) -> View {
        #[cfg(test)]
        {
            if self.staged {
                return View::Awaiting;
            }
            if let Some(selected) = &self.selected {
                return selected.view();
            }
        }
        self.receiver.view()
    }
}

/// Fresh read-only facts from the exact selected attachment at paint time.
pub(crate) struct PaintEvidence {
    pub(crate) view: View,
    pub(crate) debugger: Option<Rc<Snapshot>>,
    pub(crate) adapter_elapsed: Option<Duration>,
}

pub(crate) fn elapsed_text(elapsed: Duration) -> String {
    let millis = elapsed.as_millis();
    if millis == 0 {
        "<1 ms".into()
    } else {
        format!("{millis} ms")
    }
}

impl LabObservation {
    /// Deliberately not a cached translated label: Receiver checks the
    /// original source epoch and fixed cutoff each time a surface renders.
    #[cfg(test)]
    pub(crate) fn view(&self) -> View {
        self.0.borrow().view()
    }

    /// Sample the same attachment. A fresh packet and actual immutable host
    /// metadata were associated when accepted; no matching solely on wire pin.
    pub(crate) fn debugger(&self) -> (View, Option<Rc<Snapshot>>) {
        let evidence = self.evidence();
        (evidence.view, evidence.debugger)
    }

    /// Measured adapter time and completed metadata travel with the exact
    /// accepted terminal. Never adopt UI time or infer status from it.
    pub(crate) fn evidence(&self) -> PaintEvidence {
        let state = self.0.borrow();
        let view = state.view();
        let visible = matches!(view, View::Observed(observation) if observation.terminal.is_some());
        PaintEvidence {
            view,
            debugger: if visible {
                state.debugger.clone()
            } else {
                None
            },
            adapter_elapsed: if visible { state.adapter_elapsed } else { None },
        }
    }
}
