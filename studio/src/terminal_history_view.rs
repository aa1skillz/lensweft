//! Projection used by the Studio card and the private real-owner witness.
//! The borrowed feed revalidates each row; this creates no history or events.
use super::{HistoryView, OwnerTerminal, ValueAvailability};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HistoryRow {
    pub(super) terminal: OwnerTerminal,
    pub(super) completed_steps: Option<usize>,
    pub(super) text_bound: bool,
}

pub(super) fn recent<'a>(history: &'a HistoryView<'_>) -> impl Iterator<Item = HistoryRow> + 'a {
    history.frames().take(8).map(|frame| HistoryRow {
        terminal: frame.terminal,
        completed_steps: frame.debugger.map(|detail| detail.completed_steps),
        text_bound: frame
            .debugger
            .is_some_and(|detail| detail.values == ValueAvailability::BoundText),
    })
}
