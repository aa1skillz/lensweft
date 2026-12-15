//! Selected-presentation read of the existing M05 owner health service.
use super::{Attachment, Composition};
use crate::text_run_session::local_run_health::Frame;

impl Composition {
    /// Read only for the current selected ticket's delivered receipt.
    /// This does not attest native mount, confer control or carry an
    /// observation across the original source's retirement.
    pub(crate) fn selected_local_health(&self, attachment: &Attachment) -> Option<Frame> {
        if !self.has_current_frame(attachment) {
            return None;
        }
        let frame = self.session.local_run_health().read()?;
        self.has_current_frame(attachment).then_some(frame)
    }
}
