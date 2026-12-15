//! Passive snapshots of already observed Runtime evidence. This is not a
//! live debugger, action authority, command endpoint, or durable event log.
use crate::{portable_text, simulation};
use lensweft_editor::Id;

/// The provenance stays distinct even when node IDs are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Revision of the validated, effect-free draft.
    DraftSimulation { revision: u64 },
    /// The host's selected pin. A refusal can precede verifying it.
    PortableText { selected_revision: [u8; 32] },
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Preview(simulation::Status),
    TextCompleted,
    /// Original typed result, including any observed Stop/Cancel/timeout.
    /// This is not a coordinator acknowledgement.
    TextRefused(portable_text::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentStep {
    /// Sources here run synchronously and report only between preview ticks
    /// or on return. A next planned or last completed node is not active.
    NoActiveFrameObserved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueAvailability {
    /// The preview models steps, not bound Runtime outputs.
    NotReported,
    /// This call did not produce a binding, even if a slot had an older one.
    NotProduced,
    /// A complete Text binding exists in the host slot, even if empty.
    /// Neither the value nor permission to inspect it is carried here.
    BoundText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletedKind {
    PreviewLog,
    PreviewBranch,
    BoundText,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletedStep {
    node: Id,
    kind: CompletedKind,
}

impl CompletedStep {
    pub fn node(&self) -> &Id {
        &self.node
    }

    pub fn kind(&self) -> CompletedKind {
        self.kind
    }
}

/// Insufficient or stale observation metadata, not an action's error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingEvidence {
    SelectionChanged,
    SlotWasOccupied,
    NoNewBinding,
}

/// Owned, immutable past evidence. A later snapshot cannot change this
/// history. IDs are stable document identifiers, not names, labels or
/// values. The caller must still limit visibility to its selected session.
#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    source: Source,
    state: State,
    value: ValueAvailability,
    history: Box<[CompletedStep]>,
}

impl Snapshot {
    /// Read actual preview results without advancing or polling it.
    pub fn from_preview(preview: &simulation::Simulation) -> Self {
        let history = preview
            .results()
            .iter()
            .map(|step| CompletedStep {
                node: step.id.clone(),
                kind: match step.outcome {
                    simulation::Outcome::Message(_) => CompletedKind::PreviewLog,
                    simulation::Outcome::Branch(_) => CompletedKind::PreviewBranch,
                },
            })
            .collect();
        Self {
            source: Source::DraftSimulation {
                revision: preview.plan().revision(),
            },
            state: State::Preview(preview.status()),
            value: ValueAvailability::NotReported,
            history,
        }
    }

    /// Project metadata supplied by the trusted host of an existing synchronous
    /// portable Text call. The caller must sample whether its exclusive slot
    /// was empty before calling execute and pass the node ID of the actual new
    /// binding, if any. No raw input or output value enters this API.
    ///
    /// This is not a receipt or a selection lock. A different current pin
    /// withholds the snapshot, and an unproven successful binding is not an
    /// observation. The caller must use the same selected session, and must
    /// not enqueue or replay this association across selection changes.
    pub fn from_text_return(
        selected_revision: [u8; 32],
        current_revision: [u8; 32],
        slot_was_empty: bool,
        outcome: Result<(), portable_text::Error>,
        completed_node: Option<&Id>,
    ) -> Result<Self, MissingEvidence> {
        if selected_revision != current_revision {
            return Err(MissingEvidence::SelectionChanged);
        }
        let (state, value, history): (_, _, Box<[CompletedStep]>) = match outcome {
            Ok(()) if !slot_was_empty => return Err(MissingEvidence::SlotWasOccupied),
            Ok(()) => (
                State::TextCompleted,
                ValueAvailability::BoundText,
                Box::from([CompletedStep {
                    node: completed_node.ok_or(MissingEvidence::NoNewBinding)?.clone(),
                    kind: CompletedKind::BoundText,
                }]),
            ),
            // The refusal is the evidence. An unrelated slot cannot turn
            // it into a completed frame or a claim of a value.
            Err(error) => (
                State::TextRefused(error),
                ValueAvailability::NotProduced,
                Box::from([]),
            ),
        };
        Ok(Self {
            source: Source::PortableText { selected_revision },
            state,
            value,
            history,
        })
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn current_step(&self) -> CurrentStep {
        CurrentStep::NoActiveFrameObserved
    }

    pub fn value_availability(&self) -> ValueAvailability {
        self.value
    }

    pub fn history(&self) -> &[CompletedStep] {
        &self.history
    }
}
