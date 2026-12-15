//! Authorized lab fixture only. No product launcher, new executor, or public
//! control owner. The immutable wire and absolute deadline never enter paint.
use super::*;
use lensweft_runtime::{
    live_observation::{
        Binding, Effect, Observation, Presentation, RunIdentity, Source, StopRequest, Terminal,
    },
    portable_text::{Error, Request, execute},
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    num::NonZeroU64,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const WIRE: &[u8] = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");
static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub(crate) struct LabSession {
    source: Source,
    execution: Deadline,
    scope: Rc<()>,
    signal: StopSignal,
    control: WaitControl,
    invoked: bool,
    stop: StopRequest,
    terminal: Option<Terminal>,
    debugger: Option<Rc<Snapshot>>,
}

pub(crate) struct LabAttachment {
    source_scope: Rc<()>,
    presentation: Presentation,
    binding: Binding,
    observer: LabObservation,
}

impl LabAttachment {
    pub(crate) fn observation(&self) -> LabObservation {
        self.observer.clone()
    }

    pub(crate) fn presentation(&self) -> Presentation {
        self.presentation
    }

    pub(crate) fn same_session(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.source_scope, &other.source_scope)
    }

    /// Detaching this reader never revokes the host or another presentation.
    pub(crate) fn detach(&self) {
        let mut state = self.observer.0.borrow_mut();
        state.receiver.detach();
        state.debugger = None;
    }
}

impl Drop for LabAttachment {
    fn drop(&mut self) {
        // An abandoned pending surface can still have a cloned reader.
        // Retire only this attachment, not the source or its other views.
        self.detach();
    }
}

impl LabSession {
    pub(crate) fn new() -> Self {
        let id = RUN_SEQUENCE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("fixture run numbers exhausted");
        let identity = RunIdentity::new(
            NonZeroU64::new(id).unwrap(),
            NonZeroU64::MIN,
            Sha256::digest(WIRE).into(),
        );
        Self::with_identity(identity)
    }

    fn with_identity(identity: RunIdentity) -> Self {
        let signal = StopSignal::default();
        let control = signal.control();
        Self {
            source: Source::new(identity, Deadline::after(Duration::from_secs(60)).unwrap()),
            execution: Deadline::after(Duration::from_secs(30)).unwrap(),
            scope: Rc::new(()),
            signal,
            control,
            invoked: false,
            stop: StopRequest::Unobserved,
            terminal: None,
            debugger: None,
        }
    }

    pub(crate) fn attach(&self, presentation: Presentation) -> LabAttachment {
        let mut state = AttachmentState::default();
        let binding = state.receiver.bind(&self.source, presentation);
        LabAttachment {
            source_scope: self.scope.clone(),
            presentation,
            binding,
            observer: LabObservation(Rc::new(RefCell::new(state))),
        }
    }

    pub(crate) fn refresh(&self, target: &LabAttachment) -> bool {
        let Some(packet) = self.source.capture(&target.binding) else {
            return false;
        };
        let mut state = target.observer.0.borrow_mut();
        if !state.receiver.deliver(packet) {
            return false;
        }
        state.debugger.clone_from(&self.debugger);
        true
    }

    pub(crate) fn identity(&self) -> RunIdentity {
        self.source.identity()
    }

    pub(crate) fn original_expiry(&self) -> Instant {
        self.execution.expires_at()
    }

    /// An explicit fixture request only, not an exported UI route. This
    /// source does not own Wave K's crate-private admission/Stop owner.
    pub(crate) fn request_stop_for_fixture(&mut self) {
        self.signal.stop();
        self.stop = StopRequest::Requested;
        self.record();
    }

    pub(crate) fn run_once(&mut self) -> bool {
        if self.invoked {
            return false;
        }
        self.invoked = true;
        let pin = self.source.identity().revision;
        let mut slot = None;
        let empty = slot.is_none();
        let result = execute(
            Request {
                workflow: WIRE,
                revision_hash: pin,
                inputs: &HashMap::new(),
                control: &self.control,
                deadline: self.execution,
            },
            &mut slot,
        );
        let terminal = match &result {
            Ok(()) if slot.is_some() => Terminal::Completed,
            Err(Error::Wait(WaitError::Stopped)) => Terminal::ObservedStop,
            Err(Error::Wait(WaitError::Cancelled)) => Terminal::Cancelled,
            Err(Error::Wait(WaitError::TimedOut)) => Terminal::TimedOut,
            Err(Error::StaleRevision) => Terminal::StaleRevision,
            _ => Terminal::Refused,
        };
        self.debugger = Snapshot::from_text_return(
            pin,
            self.source.identity().revision,
            empty,
            result,
            slot.as_ref().map(|bound| &bound.node_id),
        )
        .ok()
        .map(Rc::new);
        // The output lives only in this local slot. Don't enter it into the
        // presentation packet, a debug log, or a second executor.
        drop(slot);
        self.terminal = Some(terminal);
        self.record();
        true
    }

    fn record(&mut self) {
        // A disconnected or expired display may refuse the update. This
        // changes neither the fixture's action deadline nor real result.
        let _ = self.source.record(Observation {
            stop: self.stop,
            terminal: self.terminal,
            effect: Effect::Unreported,
        });
    }
}

#[cfg(test)]
#[path = "wave_k_session_tests.rs"]
mod tests;
