//! A run that waits before its steps, so that a person can look at what is there
//! and then let it go on. Nothing is run twice and nothing is changed by looking.
use super::{ask::LOOK_AGAIN, first_rows::ROWS, Budget, Failure, StepRows, Value, MAX_RUN_TIME};
use crate::csv::DataTable;
use lensweft_editor::Id;
use std::collections::HashMap;

/// Where a run waits, and what its steps gave until now. Workflow data,
/// intentionally without Debug.
#[derive(Clone, Copy)]
pub struct Halt<'a> {
    /// The step that comes next. It has not begun.
    pub node: &'a Id,
    /// The step that was completed last.
    pub done: Option<&'a Id>,
    pub(super) values: &'a HashMap<Id, Value>,
}

impl Halt<'_> {
    /// What this variable has now. An answer of the user is not here.
    pub fn value(&self, variable: &Id) -> Option<&Value> {
        self.values.get(variable)
    }

    /// The start of a table, cut short like `RunReport::first_rows`. Its node is
    /// the step that comes next.
    pub fn first_rows(&self, variable: &Id) -> Option<StepRows> {
        match self.values.get(variable)? {
            Value::Table(table) => Some(StepRows::new(self.node, variable, table, ROWS)),
            _ => None,
        }
    }

    /// The whole table, to look at while the run waits. The rows are shared with
    /// the run, so this copies no cell.
    pub fn table(&self, variable: &Id) -> Option<DataTable> {
        match self.values.get(variable)?.copy() {
            Value::Table(table) => Some(table),
            _ => None,
        }
    }
}

/// One stop on the screen. Letting go of it takes it away: the run goes on or
/// has ended.
pub trait Held {
    /// Whether the person let the run go on. This must return at once.
    fn goes_on(&self) -> bool;
}

/// The person who goes through a run step by step.
pub trait Stepper {
    /// Before every step of the workflow itself, in every round of a loop and
    /// also before an If, a loop and a Try. A subflow is one step. `None` goes on
    /// without a stop. This must return at once: copy what is needed.
    fn before(&self, halt: Halt<'_>) -> Option<Box<dyn Held>>;
}

/// Time that the person looks is not working time of the run, but all of it
/// counts for `MAX_RUN_TIME`. Stop ends the run here without the next step.
pub(super) fn hold(halt: Halt<'_>, budget: &mut Budget<'_>) -> Result<(), Failure> {
    // The steps of a subflow are not on the screen.
    if !budget.calls.is_empty() {
        return Ok(());
    }
    let Some(held) = budget.stepper.and_then(|stepper| stepper.before(halt)) else {
        return Ok(());
    };
    budget.waiting(MAX_RUN_TIME, |budget| loop {
        // Stop wins over a press that comes with it.
        budget.check()?;
        if held.goes_on() {
            return Ok(());
        }
        let pause = budget.control.delay(LOOK_AGAIN, budget.deadline);
        pause.map_err(Failure::Wait)?;
    })
}
