//! Consuming workflow intake for a trusted isolated host, not a dispatch entry
//! point or an authority check. It cannot open files or alter Queue state.

use super::{execute, validate_inputs, Context, Outcome, Request};
use lensweft_editor::{
    workflow::{WorkflowDraft, MAX_WORKFLOW_BYTES},
    Id, Input,
};
use lensweft_wait::{Deadline, WaitControl};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

/// Static, redacted refusal before a terminal result can be issued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Aborted;

/// One observed terminal result, never success or authority to update an item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum Terminal {
    BusinessFailed,
    Aborted,
}

/// One selected revision and its original controls. No caller-populated fields,
/// duplication, reinstate operation, runtime permissions or printable inputs.
#[must_use]
pub struct Run<'a> {
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
    veto: &'a WaitControl,
    deadline: Deadline,
    revision: [u8; 32],
    approved_wire: &'a [u8],
    received: usize,
    difference: u8,
}

/// A prepared, single-use terminal handoff, not a receipt or a grant.
/// It retains no workflow, values or diagnostics and cannot be inspected.
#[must_use = "preparing a terminal does not return a receipt"]
pub struct PreparedTerminal<'a> {
    raised: bool,
    control: &'a WaitControl,
    veto: &'a WaitControl,
    deadline: Deadline,
}

impl PreparedTerminal<'_> {
    /// Return only the masked status under the same original controls and
    /// deadline. A prepared outcome alone cannot become visible. This last
    /// cooperative sample is not an atomic transaction with cancellation,
    /// acknowledgement, or durable publication.
    ///
    /// ```compile_fail,E0382
    /// use lensweft_runtime::portable_business::host::PreparedTerminal;
    ///
    /// fn cannot_release_twice(terminal: PreparedTerminal<'_>) {
    ///     let _first = terminal.release();
    ///     let _second = terminal.release();
    /// }
    /// ```
    pub fn release(self) -> Terminal {
        if self.raised && check(self.control, self.veto, self.deadline).is_ok() {
            Terminal::BusinessFailed
        } else {
            Terminal::Aborted
        }
    }
}

fn check(control: &WaitControl, veto: &WaitControl, deadline: Deadline) -> Result<(), Aborted> {
    control.check().map_err(|_| Aborted)?;
    if deadline.remaining().is_zero() {
        return Err(Aborted);
    }
    veto.check().map_err(|_| Aborted)
}

impl<'a> Run<'a> {
    /// Reuse the trusted host's existing approved request, not a new grant.
    /// Its captured bytes and independently pinned revision must agree with
    /// this editor snapshot. Never mint the request from arriving chunks.
    /// The separate veto can only suppress a result.
    pub fn from_editor(
        editor: &'a WorkflowDraft,
        approved: Request<'a>,
        context: Context,
        veto: &'a WaitControl,
    ) -> Result<Self, Aborted> {
        if context != Context::Isolated || approved.workflow.len() > MAX_WORKFLOW_BYTES {
            return Err(Aborted);
        }
        let control = approved.control;
        let original = approved.deadline;
        let cap = Deadline::after(Duration::from_secs(30)).map_err(|_| Aborted)?;
        let deadline = if original.expires_at() <= cap.expires_at() {
            original
        } else {
            cap
        };
        check(control, veto, deadline)?;

        let wire = editor.to_bytes().map_err(|_| Aborted)?;
        if wire.len() != approved.workflow.len() {
            return Err(Aborted);
        }
        let mut hash = Sha256::new();
        for (part, expected) in wire.chunks(16384).zip(approved.workflow.chunks(16384)) {
            check(control, veto, deadline)?;
            if part != expected {
                return Err(Aborted);
            }
            hash.update(part);
        }
        let revision: [u8; 32] = hash.finalize().into();
        if revision != approved.revision_hash {
            return Err(Aborted);
        }
        check(control, veto, deadline)?;
        // The independent selection matched; reject unsupported shape or
        // invalid trusted bindings before opening frame intake. Never expose
        // an identifier, value or internal validation reason here.
        let validation = validate_inputs(editor, approved.inputs);
        check(control, veto, deadline)?;
        validation.map_err(|_| Aborted)?;
        Ok(Self {
            inputs: approved.inputs,
            control,
            veto,
            deadline,
            revision,
            approved_wire: approved.workflow,
            received: 0,
            difference: 0,
        })
    }

    /// Compare a nonempty chunk with the corresponding independently
    /// approved bytes. Refuse empty/oversized chunks or a dead control.
    /// A content mismatch is private until EOF; never keep the input bytes.
    pub fn feed(mut self, chunk: &[u8]) -> Result<Self, Aborted> {
        check(self.control, self.veto, self.deadline)?;
        if chunk.is_empty() {
            return Err(Aborted);
        }
        let end = self.received.checked_add(chunk.len()).ok_or(Aborted)?;
        let expected = self.approved_wire.get(self.received..end).ok_or(Aborted)?;
        for (actual, pinned) in chunk.chunks(16384).zip(expected.chunks(16384)) {
            check(self.control, self.veto, self.deadline)?;
            // Consume every byte in this block. No mismatch-dependent early
            // response, diagnostic, buffer copy or reset.
            for (&a, &b) in actual.iter().zip(pinned) {
                self.difference |= a ^ b;
            }
        }
        check(self.control, self.veto, self.deadline)?;
        self.received = end;
        Ok(self)
    }

    /// Keep an admitted run pending after the trusted source reports that
    /// no bytes are available yet. A dead original control, veto or deadline
    /// consumes the run as masked `Aborted`. The unchanged absolute deadline
    /// lets the caller bound its own wait; no I/O, EOF or terminal is inferred.
    pub fn continue_pending(self) -> Result<(Self, Deadline), Aborted> {
        check(self.control, self.veto, self.deadline)?;
        let deadline = self.deadline;
        Ok((self, deadline))
    }

    /// Complete and release immediately after the trusted caller observes
    /// EOF. An expected byte count alone is not proof of EOF.
    pub fn finish(self) -> Terminal {
        self.prepare_terminal_at_eof().release()
    }

    /// Evaluate after independently observed EOF without releasing a result.
    /// This runs the existing canonical evaluator on the approved bytes only
    /// after full equality. A trusted caller can keep the opaque handoff until
    /// its existing release boundary without relaxing the original controls.
    pub fn prepare_terminal_at_eof(self) -> PreparedTerminal<'a> {
        let raised = check(self.control, self.veto, self.deadline).is_ok()
            && self.received == self.approved_wire.len()
            && self.difference == 0
            && matches!(
                execute(
                    Request {
                        // The received wire matched at the caller's observed EOF.
                        workflow: self.approved_wire,
                        revision_hash: self.revision,
                        inputs: self.inputs,
                        control: self.control,
                        deadline: self.deadline,
                    },
                    Context::Isolated,
                ),
                Outcome::Raised(_)
            );
        PreparedTerminal {
            raised,
            control: self.control,
            veto: self.veto,
            deadline: self.deadline,
        }
    }
}
