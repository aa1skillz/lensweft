//! Passive, in-process observer for one trusted host operation. Not a transport.
//! Sample on the host, not in a paint callback: WaitControl::check takes a lock.
//! Only Frame crosses the presentation boundary; neither endpoint is a UI handle.
use lensweft_wait::{Deadline, WaitControl, WaitError};
use std::sync::{Arc, OnceLock, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hidden {
    Disconnected,
    Revoked,
    Stale,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Latch {
    NotObserved,
    StopRequested,
    CancelRequested,
    Unavailable,
}

/// A point-in-time observation. None means *no return observed*, never "running".
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Frame<T> {
    Hidden(Hidden),
    Observed { latch: Latch, terminal: Option<T> },
}

struct Slot<T> {
    until: Deadline,
    terminal: OnceLock<T>,
}

pub(super) struct Monitor<'a, T> {
    control: &'a WaitControl,
    slot: Result<Arc<Slot<T>>, Hidden>,
}

/// The trusted host binds this once to the original call, not to the currently
/// selected UI row. No lookup by display label, reused ID or workflow hash.
pub(super) struct Return<E, T> {
    slot: Weak<Slot<T>>,
    classify: fn(&Result<(), E>) -> T,
}

/// New pair for each selection/attempt, even when its bytes and IDs are identical.
/// until is the host's original display cutoff, never a source of authority.
pub(super) fn observe<E, T: Copy>(
    control: &WaitControl,
    until: Deadline,
    classify: fn(&Result<(), E>) -> T,
) -> (Monitor<'_, T>, Return<E, T>) {
    let slot = Arc::new(Slot {
        until,
        terminal: OnceLock::new(),
    });
    let receipt = Return {
        slot: Arc::downgrade(&slot),
        classify,
    };
    (
        Monitor {
            control,
            slot: Ok(slot),
        },
        receipt,
    )
}

impl<E, T> Return<E, T> {
    /// One-shot delivery. Never retain the runtime result or inspect its payload.
    pub(super) fn record(self, result: &Result<(), E>) {
        if let Some(slot) = self.slot.upgrade() {
            if !slot.until.remaining().is_zero() {
                let _ = slot.terminal.set((self.classify)(result));
            }
        }
    }
}

impl<T: Copy> Monitor<'_, T> {
    /// Permanently detach the slot. In-flight returns cannot address its replacement.
    pub(super) fn hide(&mut self, reason: Hidden) {
        if self.slot.is_ok() {
            self.slot = Err(reason);
        }
    }

    pub(super) fn sample(&mut self) -> Frame<T> {
        let slot = match &self.slot {
            Ok(slot) => slot,
            Err(reason) => return Frame::Hidden(*reason),
        };
        if !slot.until.remaining().is_zero() {
            let terminal = slot.terminal.get().copied();
            // This latch sample may be later than the return. It never
            // rewrites that outcome or acknowledges a global Stop.
            let latch = match self.control.check() {
                Ok(()) => Latch::NotObserved,
                Err(WaitError::Stopped) => Latch::StopRequested,
                Err(WaitError::Cancelled) => Latch::CancelRequested,
                Err(_) => Latch::Unavailable,
            };
            if !slot.until.remaining().is_zero() {
                return Frame::Observed { latch, terminal };
            }
        }
        self.hide(Hidden::Stale);
        Frame::Hidden(Hidden::Stale)
    }
}
