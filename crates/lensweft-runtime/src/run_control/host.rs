//! Private host owner for one in-process, effect-free attempt at a time.
//! One lock orders ownership, Stop acceptance and final delivery. It is not a
//! durable coordinator, acknowledgement, grant, or external-effect protocol.
use super::{Connection, Evidence, RunIdentity, Status, StopProgress, Terminal, TerminalKind};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use std::{
    num::NonZeroU64,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Denied {
    Stale,
    Busy,
    Terminal,
    Disconnected,
    Unavailable,
    Wait(WaitError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Wait(WaitError),
    Refused,
    StaleRevision,
}

static LAST: Mutex<u64> = Mutex::new(0);

fn generation(last: &Mutex<u64>) -> Result<NonZeroU64, Denied> {
    let mut n = last.lock().map_err(|_| Denied::Unavailable)?;
    let next = n
        .checked_add(1)
        .and_then(NonZeroU64::new)
        .ok_or(Denied::Unavailable)?;
    *n = next.get();
    Ok(next)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    run: NonZeroU64,
    revision: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StopRequest(RunIdentity);

struct Attempt {
    identity: RunIdentity,
    stop: StopSignal,
    control: WaitControl,
    deadline: Deadline,
    producer_quiesced: AtomicBool,
}

impl Attempt {
    fn check_with(&self, now: impl FnOnce() -> Instant) -> Result<(), WaitError> {
        self.control.check()?;
        if now() >= self.deadline.expires_at() {
            return Err(WaitError::TimedOut);
        }
        Ok(())
    }
}

// This single-use witness stays with Work, then on the stage stack until
// the callback exits, including on unwind. It is never sent with Delivery.
struct Producer(Arc<Attempt>);

impl Drop for Producer {
    fn drop(&mut self) {
        self.0.producer_quiesced.store(true, Ordering::Release);
    }
}

pub(crate) struct Work<I> {
    input: I,
    // Last so an abandoned, unstarted Work drops its input first.
    producer: Producer,
}

impl<I> Work<I> {
    /// Consumes the work once. Only call a trusted, effect-free adapter that
    /// checks the borrowed control and original deadline. The borrow cannot
    /// escape into T. This is not a public dispatch API.
    pub(crate) fn stage<T>(
        self,
        f: impl FnOnce(I, [u8; 32], &WaitControl, Deadline) -> Result<T, Fault>,
    ) -> Delivery<T> {
        let Self { input, producer } = self;
        let a = &producer.0;
        let identity = a.identity;
        let result = f(input, identity.revision, &a.control, a.deadline).map(Arc::new);
        drop(producer);
        Delivery { identity, result }
    }

    pub(crate) fn identity(&self) -> RunIdentity {
        self.producer.0.identity
    }
}

pub(crate) struct Delivery<T> {
    identity: RunIdentity,
    result: Result<Arc<T>, Fault>,
}

struct Active<T> {
    attempt: Arc<Attempt>,
    stop: StopProgress,
    terminal: Option<Commit<T>>,
}

struct Commit<T> {
    status: Terminal,
    value: Option<Arc<T>>,
}

impl<T> Active<T> {
    fn cancel_pending(&self) {
        if self.terminal.is_none() {
            self.attempt.control.cancel();
        }
    }
}

struct State<T> {
    connected: bool,
    selected: Option<Selection>,
    active: Option<Active<T>>,
}

impl<T> State<T> {
    fn ensure_live(&self) -> Result<(), Denied> {
        self.connected.then_some(()).ok_or(Denied::Disconnected)
    }

    fn current(&self, id: RunIdentity) -> Result<&Active<T>, Denied> {
        self.active
            .as_ref()
            .filter(|a| a.attempt.identity == id)
            .ok_or(Denied::Stale)
    }

    fn pending(&mut self, id: RunIdentity) -> Result<&mut Active<T>, Denied> {
        self.current(id)?;
        self.ensure_live()?;
        let active = self.active.as_mut().ok_or(Denied::Stale)?;
        if active.terminal.is_some() {
            return Err(Denied::Terminal);
        }
        Ok(active)
    }
}

/// Redacted facts observed together while the exact owner state is held.
pub(crate) struct LocalHealthSample {
    pub(crate) stop: StopProgress,
    pub(crate) terminal: Option<Terminal>,
    pub(crate) producer_quiesced: bool,
}

pub(crate) struct Owner<T>(Mutex<State<T>>);

impl<T> Default for Owner<T> {
    fn default() -> Self {
        Self(Mutex::new(State {
            connected: true,
            selected: None,
            active: None,
        }))
    }
}

impl<T> Owner<T> {
    fn state(&self) -> Result<MutexGuard<'_, State<T>>, Denied> {
        self.0.lock().map_err(|_| Denied::Unavailable)
    }

    pub(crate) fn select(&self, revision: [u8; 32]) -> Result<Selection, Denied> {
        let mut state = self.state()?;
        state.ensure_live()?;
        let run = generation(&LAST)?;
        let selection = Selection { run, revision };
        state.selected = Some(selection);
        let previous = state.active.take();
        if let Some(previous) = &previous {
            previous.cancel_pending();
        }
        // T's destructor is not part of the owner critical section.
        drop(state);
        drop(previous);
        Ok(selection)
    }

    pub(crate) fn start<I>(
        &self,
        selection: Selection,
        input: I,
        deadline: Deadline,
    ) -> Result<Work<I>, Denied> {
        let mut state = self.state()?;
        state.ensure_live()?;
        if state.selected != Some(selection) {
            return Err(Denied::Stale);
        }
        if state.active.as_ref().is_some_and(|a| a.terminal.is_none()) {
            return Err(Denied::Busy);
        }
        let identity = RunIdentity {
            run: selection.run,
            attempt: generation(&LAST)?,
            revision: selection.revision,
        };
        let stop = StopSignal::default();
        let attempt = Arc::new(Attempt {
            identity,
            control: stop.control(),
            stop,
            deadline,
            producer_quiesced: AtomicBool::new(false),
        });
        attempt.check_with(Instant::now).map_err(Denied::Wait)?;
        let previous = state.active.replace(Active {
            attempt: attempt.clone(),
            stop: StopProgress::Unrequested,
            terminal: None,
        });
        drop(state);
        drop(previous);
        Ok(Work {
            input,
            producer: Producer(attempt),
        })
    }

    /// Record intent only. A pending request may lose to an earlier commit.
    pub(crate) fn request_stop(&self, id: RunIdentity) -> Result<StopRequest, Denied> {
        self.request_stop_with_deadline(id, false)
    }

    /// Mounted application route only: keep intent on a live original budget.
    pub(crate) fn request_stop_live(&self, id: RunIdentity) -> Result<StopRequest, Denied> {
        self.request_stop_with_deadline(id, true)
    }

    pub(crate) fn can_request_stop_live(&self, id: RunIdentity, allow_rebind: bool) -> bool {
        self.state()
            .and_then(|mut state| {
                let active = state.pending(id)?;
                Self::check_stop_deadline(active, true)?;
                Ok(active.stop == StopProgress::Unrequested
                    || (allow_rebind && active.stop == StopProgress::Requested))
            })
            .unwrap_or(false)
    }

    fn check_stop_deadline(active: &Active<T>, require_live: bool) -> Result<(), Denied> {
        if require_live && active.attempt.deadline.remaining().is_zero() {
            return Err(Denied::Wait(WaitError::TimedOut));
        }
        Ok(())
    }

    fn request_stop_with_deadline(
        &self,
        id: RunIdentity,
        require_live: bool,
    ) -> Result<StopRequest, Denied> {
        let mut state = self.state()?;
        let active = state.pending(id)?;
        Self::check_stop_deadline(active, require_live)?;
        if require_live && active.stop == StopProgress::Accepted {
            return Err(Denied::Terminal);
        }
        if active.stop == StopProgress::Unrequested {
            active.stop = StopProgress::Requested;
        }
        Ok(StopRequest(id))
    }

    /// Accept only the current live request under the terminal lock.
    /// Repeating the same accepted request is idempotent while pending.
    pub(crate) fn accept_stop(&self, request: StopRequest) -> Result<(), Denied> {
        self.accept_stop_with_deadline(request, false)
    }

    /// Recheck the same action budget under the terminal/Stop lock.
    pub(crate) fn accept_stop_live(&self, request: StopRequest) -> Result<(), Denied> {
        self.accept_stop_with_deadline(request, true)
    }

    fn accept_stop_with_deadline(
        &self,
        request: StopRequest,
        require_live: bool,
    ) -> Result<(), Denied> {
        let mut state = self.state()?;
        let active = state.pending(request.0)?;
        Self::check_stop_deadline(active, require_live)?;
        match active.stop {
            StopProgress::Requested => {
                active.attempt.stop.stop();
                active.stop = StopProgress::Accepted;
                Ok(())
            }
            StopProgress::Accepted => Ok(()),
            StopProgress::Unrequested => Err(Denied::Stale),
        }
    }

    /// Fence late arrivals. Do not manufacture a terminal, ACK, or outcome
    /// about effects. This owner cannot reconnect or retry its lost run.
    pub(crate) fn disconnect(&self, id: RunIdentity) -> Result<(), Denied> {
        let mut state = self.state()?;
        state.current(id)?.cancel_pending();
        state.connected = false;
        Ok(())
    }

    pub(crate) fn compare_and_publish(&self, delivery: &Delivery<T>) -> Result<Terminal, Denied> {
        self.compare_and_publish_with(delivery, Instant::now)
    }

    // Sample in the same critical section as the final commit. Only this
    // module can exercise a deterministic clock witness at the boundary.
    fn compare_and_publish_with(
        &self,
        delivery: &Delivery<T>,
        now: impl FnOnce() -> Instant,
    ) -> Result<Terminal, Denied> {
        let mut state = self.state()?;
        let active = state.pending(delivery.identity)?;
        let (kind, evidence, value) = match &delivery.result {
            // Preserve terminal Wait signals already observed by the adapter.
            Err(Fault::Wait(
                reason @ (WaitError::Stopped | WaitError::Cancelled | WaitError::TimedOut),
            )) => (wait_kind(*reason, active.stop), Evidence::Adapter, None),
            other => match active.attempt.check_with(now) {
                Err(reason) => (wait_kind(reason, active.stop), Evidence::OwnerGate, None),
                Ok(()) => match other {
                    Ok(value) => (
                        TerminalKind::Completed,
                        Evidence::Adapter,
                        Some(Arc::clone(value)),
                    ),
                    Err(Fault::StaleRevision) => {
                        (TerminalKind::StaleRevision, Evidence::Adapter, None)
                    }
                    Err(_) => (TerminalKind::Refused, Evidence::Adapter, None),
                },
            },
        };
        let terminal = Terminal { kind, evidence };
        active.terminal = Some(Commit {
            status: terminal,
            value,
        });
        Ok(terminal)
    }

    pub(crate) fn status(&self, id: RunIdentity) -> Result<Status, Denied> {
        let state = self.state()?;
        let active = state.current(id)?;
        let connection = if state.connected {
            Connection::Connected
        } else {
            Connection::Disconnected
        };
        Ok(Status {
            identity: id,
            connection,
            stop: active.stop,
            terminal: active.terminal.as_ref().map(|done| done.status),
        })
    }

    /// Whether this run's one synchronous producer can no longer enter or
    /// remain inside its callback. A staged delivery can still be pending.
    /// Not a Stop ACK, a terminal, or evidence about other workers/effects.
    /// Do not expose it as readback in a detached or disconnected view.
    pub(crate) fn producer_quiesced(&self, id: RunIdentity) -> Result<bool, Denied> {
        let state = self.state()?;
        let active = state.current(id)?;
        state.ensure_live()?;
        Ok(active.attempt.producer_quiesced.load(Ordering::Acquire))
    }

    /// Health observation never waits for the owner's mutation lock or
    /// happens on a worker command path. The monotonic producer latch is
    /// sampled under the same lock as Stop, terminal and exact identity.
    pub(crate) fn local_health_sample(&self, id: RunIdentity) -> Option<LocalHealthSample> {
        let state = self.0.try_lock().ok()?;
        state.ensure_live().ok()?;
        let active = state.current(id).ok()?;
        Some(LocalHealthSample {
            stop: active.stop,
            terminal: active.terminal.as_ref().map(|done| done.status),
            producer_quiesced: active.attempt.producer_quiesced.load(Ordering::Acquire),
        })
    }

    /// An immutable result at the time of this read, not future display
    /// authority over a detached copy.
    pub(crate) fn result(&self, id: RunIdentity) -> Result<Option<Arc<T>>, Denied> {
        let state = self.state()?;
        let active = state.current(id)?;
        state.ensure_live()?;
        Ok(active.terminal.as_ref().and_then(|done| done.value.clone()))
    }
}

fn wait_kind(reason: WaitError, stop: StopProgress) -> TerminalKind {
    match reason {
        WaitError::Stopped if stop == StopProgress::Accepted => TerminalKind::ObservedStop,
        WaitError::Cancelled => TerminalKind::Cancelled,
        WaitError::TimedOut => TerminalKind::TimedOut,
        _ => TerminalKind::Refused,
    }
}

#[cfg(test)]
#[test]
fn generation_exhaustion_fails_closed_without_wrap() {
    let last = Mutex::new(u64::MAX - 1);
    assert_eq!(generation(&last), Ok(NonZeroU64::MAX));
    assert_eq!(generation(&last), Err(Denied::Unavailable));
    assert_eq!(generation(&last), Err(Denied::Unavailable));
}

#[cfg(test)]
#[test]
fn exact_owner_cutoff_follows_the_staged_leaf_without_refreshing_deadline() {
    use super::tests::{published, stage, start, terminal, Text};
    use std::time::Duration;

    let deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    let end = deadline.expires_at();
    let step = Duration::from_millis(1);
    for (sample, kind, evidence) in [
        (end - step, TerminalKind::Completed, Evidence::Adapter),
        (end, TerminalKind::TimedOut, Evidence::OwnerGate),
        (end + step, TerminalKind::TimedOut, Evidence::OwnerGate),
    ] {
        let owner = Owner::<Text>::default();
        let work = start(&owner, deadline);
        let id = work.identity();
        let accepted = stage(work);
        assert!(accepted.result.is_ok());
        assert!(owner.producer_quiesced(id).unwrap());
        assert_eq!(owner.status(id).unwrap().terminal, None);
        assert_eq!(
            owner.compare_and_publish_with(&accepted, || sample),
            Ok(terminal(kind, evidence))
        );
        if kind == TerminalKind::Completed {
            published(&owner, id);
        } else {
            assert!(owner.result(id).unwrap().is_none());
        }
        assert_eq!(
            owner.compare_and_publish_with(&accepted, || panic!("sampled after terminal")),
            Err(Denied::Terminal)
        );
    }
}

#[cfg(test)]
#[test]
fn accepted_stop_at_owner_gate_precedes_clock_equality() {
    use super::tests::{stage, start, terminal, Text};
    use std::time::Duration;

    let deadline = Deadline::after(Duration::from_secs(30)).unwrap();
    let owner = Owner::<Text>::default();
    let work = start(&owner, deadline);
    let id = work.identity();
    let staged = stage(work);
    assert!(staged.result.is_ok());
    assert!(owner.producer_quiesced(id).unwrap());
    owner.accept_stop(owner.request_stop(id).unwrap()).unwrap();
    let mut sampled = false;
    assert_eq!(
        owner.compare_and_publish_with(&staged, || {
            sampled = true;
            deadline.expires_at()
        }),
        Ok(terminal(TerminalKind::ObservedStop, Evidence::OwnerGate))
    );
    assert!(!sampled); // acceptance wins before even sampling the monotonic clock
    assert!(owner.result(id).unwrap().is_none());
}

#[cfg(test)]
#[test]
fn local_health_sample_refuses_contention_without_waiting_or_dropping_work() {
    use std::{sync::mpsc, thread, time::Duration};
    let owner = Owner::<()>::default();
    let selection = owner.select([0; 32]).unwrap();
    let work = owner
        .start(
            selection,
            (),
            Deadline::after(Duration::from_secs(30)).unwrap(),
        )
        .unwrap();
    let id = work.identity();
    assert!(!owner.local_health_sample(id).unwrap().producer_quiesced);
    let holder = owner.state().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::scope(|scope| {
        let owner = &owner;
        scope.spawn(move || tx.send(owner.local_health_sample(id).is_none()).unwrap());
        let refused_before_release = rx.recv_timeout(Duration::from_secs(2));
        drop(holder);
        assert_eq!(refused_before_release, Ok(true));
    });
    assert!(!owner.local_health_sample(id).unwrap().producer_quiesced);
    drop(work);
    assert!(owner.local_health_sample(id).unwrap().producer_quiesced);
}
