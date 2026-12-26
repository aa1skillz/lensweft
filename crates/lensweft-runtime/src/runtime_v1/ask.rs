//! Request confirmation, version 2: the run asks the person at the computer
//! and goes on with the answer. The host only shows the question. How long it
//! may stand, Stop and what silence means are decided here.
use super::{operation::Binding, Budget, Failure, Value};
use crate::portable_text::MAX_TEXT_BYTES;
use lensweft_editor::{CatalogAction, Id, Input};
use lensweft_wait::Deadline;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// An answer is seen at most this much later. Stop is seen at once.
pub(super) const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What a step asks. The text comes from the workflow and its data: show it as
/// plain text, and never as part of the application itself.
#[derive(Clone, Copy)]
pub struct Question<'a> {
    pub node: &'a Id,
    pub message: &'a str,
    /// When the question ends by itself. No answer until then means no.
    pub ends: Instant,
}

/// One question on the screen. Dropping it takes the question away: it was
/// answered, its time is over, or the run ended.
pub trait Asked {
    /// The answer, as soon as there is one. Only an act of the person may be a
    /// yes. A closed question is a no. This must return at once.
    fn answer(&self) -> Option<bool>;
}

/// Shows questions of a run to the person who started it.
pub trait Person {
    /// `None` if it cannot be shown now, which ends the run. This must return at
    /// once, and the question must not take a key that was meant for something
    /// else as an answer.
    fn ask(&self, question: Question<'_>) -> Option<Box<dyn Asked>>;
}

pub(super) struct Confirm<'a> {
    message: Binding<'a>,
    timeout: Duration,
    approved: &'a Id,
}

impl<'a> Confirm<'a> {
    pub(super) fn admit(node: &'a CatalogAction, person: bool) -> Result<Self, Failure> {
        let bindings = node.bindings();
        let message = bindings.inputs.get("message");
        let Some(Input::Duration(timeout)) = bindings.inputs.get("timeout") else {
            return Err(Failure::InvalidBinding);
        };
        let timeout = timeout.confirm_timeout().ok_or(Failure::InvalidBinding)?;
        let approved = bindings.outputs.get("approved");
        let confirm = Self {
            message: Binding::text(message.ok_or(Failure::InvalidBinding)?)?,
            timeout: Duration::from_millis(u64::from(timeout.millis())),
            approved: approved.ok_or(Failure::InvalidBinding)?,
        };
        if let Binding::Literal(text) = confirm.message {
            fits(text)?;
        }
        if !person {
            return Err(Failure::NoPerson);
        }
        Ok(confirm)
    }

    pub(super) fn message(&self) -> &Binding<'a> {
        &self.message
    }

    pub(super) fn approved(&self) -> &'a Id {
        self.approved
    }

    /// Time that the person takes is not working time of the run, but all of it
    /// counts for the longest time that a run may take.
    pub(super) fn evaluate(
        &self,
        node: &Id,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        person: Option<&dyn Person>,
        budget: &mut Budget<'_>,
    ) -> Result<bool, Failure> {
        let message = self.message.resolve(host, values)?;
        fits(message)?;
        budget.check()?;
        budget.waiting(self.timeout, |budget| {
            self.wait_for(node, message, person, budget)
        })
    }

    fn wait_for(
        &self,
        node: &Id,
        message: &str,
        person: Option<&dyn Person>,
        budget: &Budget<'_>,
    ) -> Result<bool, Failure> {
        let ends = (Instant::now() + self.timeout).min(budget.deadline.expires_at());
        let question = Question {
            node,
            message,
            ends,
        };
        let person = person.ok_or(Failure::NoPerson)?;
        let asked = person.ask(question).ok_or(Failure::NoPerson)?;
        loop {
            // Stop wins over an answer that comes with it, and an answer that
            // is there wins over the end of its time.
            budget.check()?;
            if let Some(answer) = asked.answer() {
                return Ok(answer);
            }
            let left = ends.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            let pause = budget.control.delay(left.min(LOOK_AGAIN), budget.deadline);
            pause.map_err(Failure::Wait)?;
        }
    }
}

impl Budget<'_> {
    /// Something outside of the run may take this long. Afterwards the working time
    /// that was left before is there again.
    pub(super) fn waiting<T>(
        &mut self,
        longest: Duration,
        wait: impl FnOnce(&Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let (work, began) = (self.deadline, Instant::now());
        self.start_wait(longest);
        let result = wait(self);
        // A Try can go on after a failure, with the time that it really took.
        self.deadline = self.after_wait(work, began.elapsed());
        let given = result?;
        self.check()?;
        Ok(given)
    }

    /// The working time that was left before a wait which took only this long.
    fn after_wait(&self, before: Deadline, took: Duration) -> Deadline {
        match self.waits_until {
            Some(cap) => before.extended(took, cap),
            None => before,
        }
    }
}

fn fits(message: &str) -> Result<(), Failure> {
    if message.trim().is_empty() {
        return Err(Failure::InvalidBinding);
    }
    if message.len() > MAX_TEXT_BYTES {
        return Err(Failure::Limit);
    }
    Ok(())
}
