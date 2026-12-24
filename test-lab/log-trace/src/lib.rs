//! Test-only crossing from a validated single-node fixture to a run-local diagnostic.
#![cfg(test)]
#![forbid(unsafe_code)]

use lensweft_catalog::{resolve, Binding, Effect, Field, FieldType, Kind, Role};
use lensweft_editor::workflow::{decode, OpenedWorkflow};
use lensweft_editor::{Action, Node};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use serde_json::json;

mod tests;

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Disabled,
    Unsupported,
    Capability,
    InvalidInput,
    UnresolvedEffect,
    Full,
    Wait(WaitError),
}

// Slice A has no grants. Even a future capability added to log must fail closed.
fn check_action(id: &str, version: u32) -> Result<(), Refusal> {
    let entry = resolve(id, Some(version)).map_err(|_| Refusal::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Refusal::Unsupported);
    };
    if !action.capabilities.is_empty() {
        return Err(Refusal::Capability);
    }
    match (entry.id, action.version, &action.effect, action.fields) {
        (
            "system.log",
            1,
            Effect::Conditional,
            [Field {
                key: "message",
                role: Role::Input,
                ty: FieldType::Text,
                required: true,
                ..
            }],
        ) if Role::Input.modes().contains(&Binding::Literal) => Ok(()),
        _ => Err(Refusal::Unsupported),
    }
}

#[derive(Default)]
struct Profile {
    run_trace: bool,
    // Trusted fixture classification outside the workflow. Unclassified text is private.
    public_literal: Option<&'static str>,
}

struct RunTrace {
    workflow: Vec<u8>,
    unresolved_effect: bool,
    profile: Profile,
    run: u64,
    attempt: u32,
    lines: Vec<String>,
}

// The exclusive borrow pins the run, profile and sequence through admission.
// The prepared line cannot be redirected to another run or given a fresh budget.
struct Prepared<'a> {
    trace: &'a mut RunTrace,
    line: String,
    deadline: Deadline,
    control: &'a WaitControl,
}

fn check_wait(deadline: Deadline, control: &WaitControl) -> Result<(), Refusal> {
    control.check().map_err(Refusal::Wait)?;
    if deadline.remaining().is_zero() {
        return Err(Refusal::Wait(WaitError::TimedOut));
    }
    Ok(())
}

impl Prepared<'_> {
    fn dispatch(self) -> Result<(), Refusal> {
        // Successful admission linearizes at the final stop-latch read.
        // The monotonic time check can only veto it. A later stop cannot retract it.
        check_wait(self.deadline, self.control)?;
        self.trace.lines.push(self.line);
        Ok(())
    }
}

impl RunTrace {
    fn prepare<'a>(
        &'a mut self,
        iteration: u32,
        deadline: Deadline,
        control: &'a WaitControl,
    ) -> Result<Prepared<'a>, Refusal> {
        if self.unresolved_effect {
            return Err(Refusal::UnresolvedEffect);
        }
        if !self.profile.run_trace {
            return Err(Refusal::Disabled);
        }
        if self.run == 0 || self.attempt == 0 {
            return Err(Refusal::InvalidInput);
        }
        if self.lines.len() >= 256 {
            return Err(Refusal::Full);
        }
        check_wait(deadline, control)?;

        // Adapter seam: rely on the editor's strict v1 input/output checks.
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&self.workflow) else {
            return Err(Refusal::InvalidInput);
        };
        let doc = draft.editor().document();
        let [Node::Action { id, action }] = doc.body() else {
            return Err(Refusal::Unsupported);
        };
        check_action(action.id(), action.version())?;
        // The editor normalizes a validated system.log Text literal to Log and keeps a
        // message that refers to a variable as a catalog action. This trace has no
        // authority to resolve variables: never extract a similarly named generic field.
        let Action::Log { message } = action else {
            return Err(Refusal::InvalidInput);
        };
        if message.trim().is_empty() || message.len() > 4096 {
            return Err(Refusal::InvalidInput);
        }
        let safe = match self.profile.public_literal {
            Some(text) if text == message => text.replace(
                |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'),
                "�",
            ),
            _ => "[redacted]".to_owned(),
        };
        let mut line = json!({
            "run": self.run, "revision": doc.revision(),
            "node_path": [doc.id().as_str(), id.as_str()],
            "iteration": iteration, "attempt": self.attempt, "seq": self.lines.len() + 1,
            "message": safe,
        })
        .to_string();
        line.push('\n');

        Ok(Prepared {
            trace: self,
            line,
            deadline,
            control,
        })
    }

    fn dispatch(
        &mut self,
        iteration: u32,
        deadline: Deadline,
        control: &WaitControl,
    ) -> Result<(), Refusal> {
        self.prepare(iteration, deadline, control)?.dispatch()
    }
}
