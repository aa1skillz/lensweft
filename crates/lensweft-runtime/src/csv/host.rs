//! In-process boundary for a trusted, single-action preview host. No picker,
//! grant issuer, durable run admission or IPC endpoint lives here.
use super::{Bound, DataTable, ReadError, ReadRequest};
use crate::{check_budget, GrantKey, ReadGrant};
use lensweft_wait::{Deadline, WaitControl};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Separate display decision for one specific live read grant. The trusted
/// authority supplies its own approved key and positional allowlist. Never
/// derive either from a workflow, its headers or a successful read.
pub struct DisplayApproval<'a> {
    grant: &'a ReadGrant,
    columns: &'a [bool],
    revoked: Arc<AtomicBool>,
}

impl<'a> DisplayApproval<'a> {
    pub fn from_authority(
        approved: GrantKey,
        grant: &'a ReadGrant,
        columns: &'a [bool],
    ) -> Result<Self, ReadError> {
        if approved != grant.key || grant.revoked.load(Ordering::Acquire) {
            return Err(ReadError::Denied);
        }
        Ok(Self {
            grant,
            columns,
            revoked: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    // Drop denied strings before the trusted projector can see them. Keep
    // shape and a nonempty header for the existing positional preview.
    fn redact(&self, table: &mut DataTable) {
        for (index, name) in table.columns.iter_mut().enumerate() {
            if self.columns.get(index) != Some(&true) {
                *name = "[redacted]".into();
                for row in &mut table.rows {
                    Arc::make_mut(&mut row.cells)[index] = "[redacted]".into();
                }
            }
        }
    }

    fn check(&self, request: &ReadRequest<'_>) -> Result<(), ReadError> {
        request.check()?;
        if self.revoked.load(Ordering::Acquire)
            || !request.grant.is_some_and(|g| std::ptr::eq(g, self.grant))
        {
            return Err(ReadError::Denied);
        }
        Ok(())
    }
}

/// Only a projected sample may wait for delivery. Keep this inside the
/// trusted host until the originating draft and pending token match.
pub struct PendingDisplay<'a, T> {
    request: ReadRequest<'a>,
    display: &'a DisplayApproval<'a>,
    projected: T,
}

/// A redacted sample in transit, still subject to both live authorities.
/// No access to the projection until the consuming delivery check succeeds.
pub struct QueuedDisplay<T> {
    grant: Arc<ReadGrant>,
    display_revoked: Arc<AtomicBool>,
    control: Arc<WaitControl>,
    deadline: Deadline,
    projected: T,
}

fn same_action(source: &WaitControl, receiver: &WaitControl) -> bool {
    std::ptr::eq(source, receiver)
}

impl<T> QueuedDisplay<T> {
    /// Correlate a delivery with the exact action that queued it, not just
    /// its run's shared Stop signal. This does not establish live authority:
    /// the host must still call `release` immediately before publication.
    pub fn belongs_to(&self, control: &WaitControl) -> bool {
        same_action(&self.control, control)
    }

    pub fn release(self) -> Result<T, ReadError> {
        self.grant.resource.compare(&|| {
            check_budget(&self.control, self.deadline)?;
            if self.grant.revoked.load(Ordering::Acquire)
                || self.display_revoked.load(Ordering::Acquire)
            {
                return Err(ReadError::Denied);
            }
            Ok(())
        })?;
        Ok(self.projected)
    }
}

impl<T> PendingDisplay<'_, T> {
    /// Transfer the exact authority and original budget to another thread.
    pub fn queue(
        self,
        grant: Arc<ReadGrant>,
        control: Arc<WaitControl>,
    ) -> Result<QueuedDisplay<T>, ReadError> {
        self.display.check(&self.request)?;
        if !std::ptr::eq(self.display.grant, grant.as_ref())
            || !same_action(self.request.control, &control)
        {
            return Err(ReadError::Denied);
        }
        Ok(QueuedDisplay {
            grant,
            control,
            display_revoked: self.display.revoked.clone(),
            deadline: self.request.deadline,
            projected: self.projected,
        })
    }

    /// Consume once, immediately before publication. Even a same-byte
    /// replacement while the callback was queued invalidates the result.
    pub fn release(self) -> Result<T, ReadError> {
        self.display
            .grant
            .resource
            .compare(&|| self.display.check(&self.request))?;
        Ok(self.projected)
    }
}

/// Only trusted projection code may run here. Apply the mask to headers and
/// cells (missing positions denied), retain only the bounded sample and never
/// publish from the callback. The complete table stays local to this call.
pub fn prepare<'a, T>(
    mut request: ReadRequest<'a>,
    display: Option<&'a DisplayApproval<'a>>,
    project: impl FnOnce(&Bound<DataTable>, &[bool]) -> Option<T>,
) -> Result<PendingDisplay<'a, T>, ReadError> {
    request.cap_deadline()?;
    let display = display.ok_or(ReadError::Denied)?;
    display.check(&request)?;
    let mut slot = None;
    super::execute(ReadRequest { ..request }, &mut slot)?;
    display.check(&request)?;
    let mut table = slot.ok_or(ReadError::InvalidBinding)?;
    display.redact(&mut table.value);
    display.check(&request)?;
    let projected = project(&table, display.columns).ok_or(ReadError::InvalidBinding)?;
    display.check(&request)?;
    Ok(PendingDisplay {
        request,
        display,
        projected,
    })
}

#[cfg(test)]
mod tests {
    use super::same_action;
    use lensweft_wait::{StopSignal, WaitError};
    use std::sync::Arc;

    #[test]
    fn queued_action_identity_is_distinct_from_live_authority() {
        let stop = StopSignal::default();
        let source = Arc::new(stop.control());
        let receiver = Arc::clone(&source);
        assert!(same_action(&source, &receiver));
        assert_eq!(receiver.check(), Ok(()));

        stop.stop();
        assert!(same_action(&source, &receiver));
        assert_eq!(receiver.check(), Err(WaitError::Stopped));
    }
}
