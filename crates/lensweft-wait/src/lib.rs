//! Coordinator-side polling of one target and one condition against an action deadline.
//! Probes are read-only. A satisfied condition is observation evidence for a broker
//! that must revalidate the target, deadline and stop state at dispatch.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// An absolute monotonic deadline created once when the action starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline(Instant);

impl Deadline {
    /// Accepts an action timeout between 1 ms and 1 hour, inclusive.
    pub fn after(timeout: Duration) -> Result<Self, InvalidPolicy> {
        if !(ms(1)..=ms(3_600_000)).contains(&timeout) {
            return Err(InvalidPolicy::Timeout);
        }
        Instant::now()
            .checked_add(timeout)
            .map(Self)
            .ok_or(InvalidPolicy::Timeout)
    }

    pub fn expires_at(self) -> Instant {
        self.0
    }

    /// Moves the deadline by a planned pause, but never past `cap`.
    pub fn extended(self, pause: Duration, cap: Instant) -> Self {
        Self(self.0.checked_add(pause).unwrap_or(cap).min(cap))
    }

    /// Adapters can clip each request to the remaining action budget.
    pub fn remaining(self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Exists,
    Absent,
    /// Requires a unique, visible, enabled target that can receive the intended input.
    Actionable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidPolicy {
    Timeout,
    PollInterval,
    StableDuration,
}

#[derive(Clone, Copy, Debug)]
pub struct WaitPolicy {
    condition: Condition,
    stable_for: Duration,
    poll_min: Duration,
    poll_max: Duration,
}

impl WaitPolicy {
    /// Uses the R3 bounds for stability (up to 60 s) and polling (10–1000 ms
    /// minimum, 10–5000 ms maximum). Actionability requires a positive stability window.
    pub fn new(
        condition: Condition,
        stable_for: Duration,
        poll_min: Duration,
        poll_max: Duration,
    ) -> Result<Self, InvalidPolicy> {
        if !(ms(10)..=ms(1000)).contains(&poll_min) || !(poll_min..=ms(5000)).contains(&poll_max) {
            return Err(InvalidPolicy::PollInterval);
        }
        if stable_for > ms(60_000) || (condition == Condition::Actionable && stable_for.is_zero()) {
            return Err(InvalidPolicy::StableDuration);
        }
        Ok(Self {
            condition,
            stable_for,
            poll_min,
            poll_max,
        })
    }
}

const fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Adapter-defined identity of the resolved instance and fingerprint of its relevant state
/// (for example, geometry). Both must match across the stability window.
#[derive(Debug, PartialEq, Eq)]
pub struct Target<Id, Fingerprint> {
    pub identity: Id,
    pub fingerprint: Fingerprint,
}

/// A fresh result from resolving the same configured target in the same validated scope.
#[derive(Debug, PartialEq, Eq)]
pub enum Observation<Id, Fingerprint> {
    /// Zero matches established in a fresh, accessible scope.
    Absent,
    Unique {
        target: Target<Id, Fingerprint>,
        visible: bool,
        enabled: bool,
        receives_input: bool,
    },
    /// Multiple distinct matches in the configured scope.
    Ambiguous,
    /// The scope could not be inspected, for example after access was denied.
    Inaccessible,
    /// A provider handle or snapshot could no longer prove the current state.
    Stale,
    /// The application or its provider was unavailable.
    Unavailable,
    /// The adapter lacks a capability required by the condition.
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Satisfied<Id, Fingerprint> {
    Absent,
    Target(Target<Id, Fingerprint>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitError {
    TimedOut,
    Cancelled,
    Stopped,
    Ambiguous,
    Inaccessible,
    Stale,
    Unavailable,
    Unsupported,
}

/// A one-way stop latch shared by controls in the same execution scope.
#[derive(Clone, Default)]
pub struct StopSignal(Arc<StopState>);

#[derive(Default)]
struct StopState {
    stopped: Mutex<bool>,
    changed: Condvar,
}

impl StopSignal {
    pub fn control(&self) -> WaitControl {
        WaitControl {
            stop: self.clone(),
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn stop(&self) {
        *self.0.stopped.lock().unwrap() = true;
        self.0.changed.notify_all();
    }
}

/// A per-action cancellation latch. Share a reference or `Arc` with the caller that cancels it.
pub struct WaitControl {
    stop: StopSignal,
    cancelled: AtomicBool,
}

impl WaitControl {
    pub fn cancel(&self) {
        let state = &self.stop.0;
        // Use the wait mutex for cancellation too, so a wake cannot race wait registration.
        let _stopped = state.stopped.lock().unwrap();
        self.cancelled.store(true, Relaxed);
        state.changed.notify_all();
    }

    /// Stop takes precedence when both latches are set.
    pub fn check(&self) -> Result<(), WaitError> {
        let stopped = self.stop.0.stopped.lock().unwrap();
        if *stopped {
            Err(WaitError::Stopped)
        } else if self.cancelled.load(Relaxed) {
            Err(WaitError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Wait on the calling worker, waking immediately on Stop or cancellation.
    /// A duration ending at or after the absolute deadline times out.
    pub fn delay(&self, duration: Duration, deadline: Deadline) -> Result<(), WaitError> {
        self.check()?;
        let until = Instant::now()
            .checked_add(duration)
            .unwrap_or(deadline.0)
            .min(deadline.0);
        self.wait_until(until);
        self.check()?;
        if deadline.remaining().is_zero() {
            return Err(WaitError::TimedOut);
        }
        Ok(())
    }

    fn wait_until(&self, until: Instant) {
        let state = &self.stop.0;
        let stopped = state.stopped.lock().unwrap();
        let _guard = state
            .changed
            .wait_timeout_while(
                stopped,
                until.saturating_duration_since(Instant::now()),
                |stopped| !*stopped && !self.cancelled.load(Relaxed),
            )
            .unwrap();
    }
}

/// Polls one selector without dispatching input or switching strategies.
///
/// The probe receives the same deadline and control on every call. It must return a fresh
/// observation, report unsupported checks explicitly and bound its underlying work. A result
/// arriving at or after the deadline is discarded. Blocking native work requires supervision
/// outside this function. Cancel and stop wake the wait during backoff.
///
/// Missing targets and unmet conditions are polled until the deadline. Ambiguous, inaccessible,
/// stale, unavailable and unsupported observations end the wait immediately. Stability is
/// measured across consecutive qualifying samples.
pub fn wait_for<Id: Eq, Fingerprint: Eq>(
    deadline: Deadline,
    policy: WaitPolicy,
    control: &WaitControl,
    probe: impl FnMut(Deadline, &WaitControl) -> Observation<Id, Fingerprint>,
) -> Result<Satisfied<Id, Fingerprint>, WaitError> {
    wait_with(deadline, policy, control, probe, Instant::now, |until| {
        control.wait_until(until);
    })
}

fn wait_with<Id: Eq, Fingerprint: Eq>(
    deadline: Deadline,
    policy: WaitPolicy,
    control: &WaitControl,
    mut probe: impl FnMut(Deadline, &WaitControl) -> Observation<Id, Fingerprint>,
    now: impl Fn() -> Instant,
    mut wait_until: impl FnMut(Instant),
) -> Result<Satisfied<Id, Fingerprint>, WaitError> {
    let check_budget = || {
        control.check()?;
        let observed_at = now();
        if observed_at >= deadline.0 {
            return Err(WaitError::TimedOut);
        }
        Ok(observed_at)
    };

    let mut stable = None;
    let mut interval = policy.poll_min;
    loop {
        check_budget()?;
        let observation = probe(deadline, control);
        let observed_at = check_budget()?;
        let candidate = match observation {
            Observation::Absent if policy.condition == Condition::Absent => Some(Satisfied::Absent),
            Observation::Unique { target, .. } if policy.condition == Condition::Exists => {
                Some(Satisfied::Target(target))
            }
            Observation::Unique {
                target,
                visible: true,
                enabled: true,
                receives_input: true,
            } if policy.condition == Condition::Actionable => Some(Satisfied::Target(target)),
            Observation::Absent | Observation::Unique { .. } => None,
            Observation::Ambiguous => return Err(WaitError::Ambiguous),
            Observation::Inaccessible => return Err(WaitError::Inaccessible),
            Observation::Stale => return Err(WaitError::Stale),
            Observation::Unavailable => return Err(WaitError::Unavailable),
            Observation::Unsupported => return Err(WaitError::Unsupported),
        };

        stable = if let Some(candidate) = candidate {
            interval = policy.poll_min;
            let since = match stable {
                Some((previous, since)) if previous == candidate => since,
                _ => observed_at,
            };
            if observed_at.duration_since(since) >= policy.stable_for {
                check_budget()?;
                return Ok(candidate);
            }
            Some((candidate, since))
        } else {
            None
        };

        // Clamp before adding so the wait can never extend the action deadline.
        wait_until(observed_at + interval.min(deadline.0.duration_since(observed_at)));
        interval = (interval * 2).min(policy.poll_max);
    }
}

#[cfg(test)]
mod tests;
