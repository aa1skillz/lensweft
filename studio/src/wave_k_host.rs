//! Authorized lab fixture only. No product launcher, new executor, or public
//! control owner. The immutable wire and absolute deadline never enter paint.
use super::*;
use lensweft_runtime::{
    live_observation::{
        Binding, Effect, Observation, Presentation, RunIdentity, Source, StopRequest, Terminal,
    },
    observation_handoff::{Attachment, Error as HandoffError, Handoff, Present},
    portable_text::{Error, Request, check_bindings, execute},
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    num::NonZeroU64,
    rc::Weak,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

const WIRE: &[u8] = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");
static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub(crate) struct LabSession {
    observation: Rc<RefCell<FixtureSource>>,
    wire: Vec<u8>,
    execution: Deadline,
    scope: Rc<()>,
    signal: StopSignal,
    control: WaitControl,
    invoked: bool,
    stop: StopRequest,
    terminal: Option<Terminal>,
}

struct FixtureSource {
    source: Source,
    debugger: Option<Rc<Snapshot>>,
    adapter_elapsed: Option<Duration>,
}

#[derive(Clone)]
pub(super) struct Selected {
    coordinator: Rc<RefCell<Handoff>>,
    attachment: Attachment,
}

impl Selected {
    pub(super) fn view(&self) -> View {
        match self.coordinator.borrow().view(&self.attachment) {
            Present::Selected(view) => view,
            Present::Staged => View::Awaiting,
            Present::Detached => View::Detached,
        }
    }
}

pub(crate) struct LabAttachment {
    source_scope: Rc<()>,
    source: Weak<RefCell<FixtureSource>>,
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

    pub(crate) fn defer_display(&self) {
        self.observer.0.borrow_mut().staged = true;
    }

    /// Commit the exact Wave L handoff only after the host has verified
    /// surface readiness. At this boundary the candidate needs its own fresh
    /// Wave K receipt from the exact same still-authorized source.
    pub(crate) fn select_visible(&self, prior: &Self) -> bool {
        self.select_with(prior, Handoff::commit)
    }

    fn select_with(
        &self,
        prior: &Self,
        commit: impl FnOnce(&mut Handoff, &Source, &Attachment) -> Result<(), HandoffError>,
    ) -> bool {
        if !self.same_session(prior) {
            return false;
        }
        let Some(shared) = self.source.upgrade() else {
            return false;
        };
        let observed = shared.borrow();
        let coordinator = prior
            .observer
            .0
            .borrow()
            .selected
            .as_ref()
            .map(|s| s.coordinator.clone())
            .unwrap_or_else(|| Rc::new(RefCell::new(Handoff::new(&observed.source))));
        let mut handoff = coordinator.borrow_mut();
        let Ok(attachment) = handoff.prepare(&observed.source, self.presentation) else {
            return false;
        };
        let committed = handoff.ready(&attachment).is_ok()
            && observed
                .source
                .capture(attachment.binding())
                .is_some_and(|receipt| handoff.deliver(&attachment, receipt))
            && commit(&mut handoff, &observed.source, &attachment).is_ok();
        if !committed {
            handoff.abort(&attachment);
            return false;
        }
        drop(handoff);
        let mut state = self.observer.0.borrow_mut();
        state.selected = Some(Selected {
            coordinator,
            attachment,
        });
        state.staged = false;
        state.debugger.clone_from(&observed.debugger);
        state.adapter_elapsed = observed.adapter_elapsed;
        true
    }

    /// The old window selection is invalidated by Wave L, including any
    /// staged handoff. Retain only the opaque same-source recovery anchor.
    pub(crate) fn lose_selected(&self) {
        let mut state = self.observer.0.borrow_mut();
        if let Some(selected) = state.selected.as_ref() {
            // A real window event—not an Awaiting/Expired frame—starts the
            // exact Wave L recovery state. Its previous selected and pending
            // tokens cannot qualify the replacement.
            let _recovery = selected
                .coordinator
                .borrow_mut()
                .recover_selected_loss(&selected.attachment, None);
        }
        state.receiver.detach();
        state.staged = false;
        state.debugger = None;
        state.adapter_elapsed = None;
    }

    /// No new Host, clock, pin, run or adapter. Reattach only to the
    /// original source, whose weak handle cannot keep its host alive.
    pub(crate) fn recover_visible_studio(
        &self,
        attest_ready: impl FnOnce() -> bool,
    ) -> Option<Self> {
        let source = self.source.upgrade()?;
        let observed = source.borrow();
        let mut state = AttachmentState::default();
        let binding = state.receiver.bind(&observed.source, Presentation::Studio);
        drop(observed);
        let next = Self {
            source_scope: self.source_scope.clone(),
            source: self.source.clone(),
            presentation: Presentation::Studio,
            binding,
            observer: LabObservation(Rc::new(RefCell::new(state))),
        };
        next.select_with(self, |handoff, source, ticket| {
            handoff.commit_recovery(source, ticket, |_| attest_ready())
        })
        .then_some(next)
    }

    /// A normal swap or dropped reader is not a physical loss event.
    pub(crate) fn detach(&self) {
        let mut state = self.observer.0.borrow_mut();
        if let Some(selected) = state.selected.as_ref() {
            selected
                .coordinator
                .borrow_mut()
                .disconnect(&selected.attachment);
        }
        state.receiver.detach();
        state.staged = false;
        state.debugger = None;
        state.adapter_elapsed = None;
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
    fn new_identity(pin: [u8; 32]) -> RunIdentity {
        let id = RUN_SEQUENCE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("fixture run numbers exhausted");
        RunIdentity::new(NonZeroU64::new(id).unwrap(), NonZeroU64::MIN, pin)
    }

    pub(crate) fn new() -> Self {
        Self::with_identity(Self::new_identity(Sha256::digest(WIRE).into()))
    }

    fn with_identity(identity: RunIdentity) -> Self {
        Self::assemble(
            identity,
            WIRE.to_vec(),
            Deadline::after(Duration::from_secs(30)).unwrap(),
            StopSignal::default(),
        )
    }

    /// Explicit independent test-lab admission for exact editor Save/reopen
    /// bytes. No default product route. The existing portable preflight
    /// validates pin, v1 schema, types and bindings without executing.
    pub(crate) fn from_editor_witness(wire: Vec<u8>, expected_pin: [u8; 32]) -> Option<Self> {
        let deadline = Deadline::after(Duration::from_secs(30)).ok()?;
        let signal = StopSignal::default();
        check_bindings(Request {
            workflow: &wire,
            revision_hash: expected_pin,
            inputs: &HashMap::new(),
            control: &signal.control(),
            deadline,
        })
        .ok()?;
        Some(Self::assemble(
            Self::new_identity(expected_pin),
            wire,
            deadline,
            signal,
        ))
    }

    fn assemble(
        identity: RunIdentity,
        wire: Vec<u8>,
        execution: Deadline,
        signal: StopSignal,
    ) -> Self {
        let control = signal.control();
        Self {
            observation: Rc::new(RefCell::new(FixtureSource {
                source: Source::new(identity, Deadline::after(Duration::from_secs(60)).unwrap()),
                debugger: None,
                adapter_elapsed: None,
            })),
            wire,
            execution,
            scope: Rc::new(()),
            signal,
            control,
            invoked: false,
            stop: StopRequest::Unobserved,
            terminal: None,
        }
    }

    pub(crate) fn attach(&self, presentation: Presentation) -> LabAttachment {
        let mut state = AttachmentState::default();
        let binding = state
            .receiver
            .bind(&self.observation.borrow().source, presentation);
        LabAttachment {
            source_scope: self.scope.clone(),
            source: Rc::downgrade(&self.observation),
            presentation,
            binding,
            observer: LabObservation(Rc::new(RefCell::new(state))),
        }
    }

    pub(crate) fn refresh(&self, target: &LabAttachment) -> bool {
        let observed = self.observation.borrow();
        let mut state = target.observer.0.borrow_mut();
        let delivered = if let Some(selected) = &state.selected {
            observed
                .source
                .capture(selected.attachment.binding())
                .is_some_and(|packet| {
                    selected
                        .coordinator
                        .borrow_mut()
                        .deliver(&selected.attachment, packet)
                })
        } else {
            observed
                .source
                .capture(&target.binding)
                .is_some_and(|packet| state.receiver.deliver(packet))
        };
        if delivered {
            state.debugger.clone_from(&observed.debugger);
            state.adapter_elapsed = observed.adapter_elapsed;
        }
        delivered
    }

    pub(crate) fn identity(&self) -> RunIdentity {
        self.observation.borrow().source.identity()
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
        let pin = self.identity().revision;
        let mut slot = None;
        let empty = slot.is_none();
        let started = Instant::now();
        let result = execute(
            Request {
                workflow: &self.wire,
                revision_hash: pin,
                inputs: &HashMap::new(),
                control: &self.control,
                deadline: self.execution,
            },
            &mut slot,
        );
        self.observation.borrow_mut().adapter_elapsed = Some(started.elapsed());
        let terminal = match &result {
            Ok(()) if slot.is_some() => Terminal::Completed,
            Err(Error::Wait(WaitError::Stopped)) => Terminal::ObservedStop,
            Err(Error::Wait(WaitError::Cancelled)) => Terminal::Cancelled,
            Err(Error::Wait(WaitError::TimedOut)) => Terminal::TimedOut,
            Err(Error::StaleRevision) => Terminal::StaleRevision,
            _ => Terminal::Refused,
        };
        self.observation.borrow_mut().debugger = Snapshot::from_text_return(
            pin,
            pin,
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
        let _ = self.observation.borrow_mut().source.record(Observation {
            stop: self.stop,
            terminal: self.terminal,
            effect: Effect::Unreported,
        });
    }
}

#[cfg(test)]
#[path = "wave_k_session_tests.rs"]
mod tests;
