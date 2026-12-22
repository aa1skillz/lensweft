//! Studio-local ownership for one admitted in-memory run.
//!
//! The coordinator owns execution and its output permissions. This gate owns
//! only UI publication and cancellation for the exact originating draft visit.
use super::{DraftPin, Studio};
use lensweft_wait::{StopSignal, WaitControl};
use std::{num::NonZeroU64, rc::Rc, sync::Arc};

#[derive(Clone)]
pub(super) struct Receipt {
    generation: NonZeroU64,
    visit: Rc<()>,
}

pub(super) struct RunVisit {
    pin: DraftPin,
    receipt: Receipt,
    stop: StopSignal,
    stop_requested: bool,
    terminal: bool,
}

impl RunVisit {
    /// Call only after the host has captured the matching immutable snapshot.
    /// This gate does not preflight or admit an executable workflow.
    pub(super) fn capture(
        studio: &Studio,
        generation: NonZeroU64,
    ) -> Option<(Self, Receipt, Arc<WaitControl>)> {
        let pin = DraftPin::current(studio)?;
        let receipt = Receipt {
            generation,
            visit: Rc::new(()),
        };
        let stop = StopSignal::default();
        let worker_control = Arc::new(stop.control());
        Some((
            Self {
                pin,
                receipt: receipt.clone(),
                stop,
                stop_requested: false,
                terminal: false,
            },
            receipt,
            worker_control,
        ))
    }

    /// The reported coordinator generation is checked before any payload can
    /// be presented. A local receipt also separates even equal numeric
    /// generations on different renderer visits.
    pub(super) fn accepts(&self, studio: &Studio, receipt: &Receipt, reported: NonZeroU64) -> bool {
        !self.terminal
            && receipt.generation == self.receipt.generation
            && reported == self.receipt.generation
            && Rc::ptr_eq(&self.receipt.visit, &receipt.visit)
            && self.pin.matches(studio)
    }

    pub(super) fn request_stop(
        &mut self,
        studio: &Studio,
        receipt: &Receipt,
        reported: NonZeroU64,
    ) -> bool {
        if self.stop_requested || !self.accepts(studio, receipt, reported) {
            return false;
        }
        self.stop_requested = true;
        self.stop.stop();
        // A request does not imply a terminal outcome or observed quiescence.
        true
    }

    pub(super) fn finish(
        &mut self,
        studio: &Studio,
        receipt: &Receipt,
        reported: NonZeroU64,
    ) -> bool {
        if !self.accepts(studio, receipt, reported) {
            return false;
        }
        self.terminal = true;
        true
    }
}

impl Drop for RunVisit {
    fn drop(&mut self) {
        // Replacement/close retires this owner only and cannot stop a new run.
        if !self.terminal {
            self.stop.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{Document, Draft};
    use gpui::TestAppContext;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use lensweft_wait::WaitError;

    #[gpui::test]
    fn studio_run_owner_rejects_other_generation_and_same_wire_replacement(
        app: &mut TestAppContext,
    ) {
        let (studio, cx) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
        let wire = include_bytes!("../samples/repair-text.lwflow");
        let reopen = |s: &mut Studio, w: &mut gpui::Window, c: &mut gpui::Context<Studio>| {
            let OpenedWorkflow::Editable(document) = decode(wire).unwrap() else {
                panic!("synthetic authored fixture must open");
            };
            s.replace_document(Document::Editable(Box::new(Draft::new(document))), "", w, c);
        };
        studio.update_in(cx, |s, w, c| reopen(s, w, c));
        let generation = NonZeroU64::new(7).unwrap();
        let wrong = NonZeroU64::new(8).unwrap();
        let (mut old, old_receipt, old_control) =
            studio.read_with(cx, |s, _| RunVisit::capture(s, generation).unwrap());
        studio.read_with(cx, |s, _| {
            assert!(old.accepts(s, &old_receipt, generation));
            assert!(!old.accepts(s, &old_receipt, wrong));
            assert!(!old.request_stop(s, &old_receipt, wrong));
        });
        assert!(old_control.check().is_ok());
        studio.update_in(cx, |s, w, c| reopen(s, w, c));
        let (mut fresh, fresh_receipt, fresh_control) =
            studio.read_with(cx, |s, _| RunVisit::capture(s, generation).unwrap());
        studio.read_with(cx, |s, _| {
            assert!(!old.accepts(s, &old_receipt, generation));
            assert!(!fresh.accepts(s, &old_receipt, generation));
            assert!(!fresh.request_stop(s, &old_receipt, generation));
            assert!(fresh.accepts(s, &fresh_receipt, generation));
        });
        drop(old);
        assert!(matches!(old_control.check(), Err(WaitError::Stopped)));
        assert!(fresh_control.check().is_ok());
        studio.read_with(cx, |s, _| {
            assert!(fresh.request_stop(s, &fresh_receipt, generation));
            assert!(!fresh.request_stop(s, &fresh_receipt, generation));
            assert!(fresh.finish(s, &fresh_receipt, generation));
            assert!(!fresh.finish(s, &fresh_receipt, generation));
        });
        assert!(matches!(fresh_control.check(), Err(WaitError::Stopped)));
    }
}
