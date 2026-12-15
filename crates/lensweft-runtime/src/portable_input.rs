//! In-memory preparation of one explicit Text edge between existing host calls.
//! No workflow evaluation, type coercion, dispatch or grants.

use crate::{portable_text::MAX_TEXT_BYTES, Bound};
use lensweft_editor::{Id, Input};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use std::collections::{hash_map::Entry, HashMap};

/// An edge selected by the host, not inferred from a value or a label.
pub struct TextEdge<'a> {
    pub producer_node: &'a Id,
    pub producer_destination: &'a Id,
    pub consumer_input: &'a Id,
}

/// A refusal contains neither the Text nor any workflow or variable identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    SourceMismatch,
    Occupied,
    TooLarge,
    Wait(WaitError),
}

fn check(control: &WaitControl, deadline: Deadline) -> Result<(), Error> {
    control.check().map_err(Error::Wait)?;
    if deadline.remaining().is_zero() {
        return Err(Error::Wait(WaitError::TimedOut));
    }
    Ok(())
}

impl TextEdge<'_> {
    /// Consume a Text result into a vacant input. On refusal the map is unchanged.
    ///
    /// Use the same control and absolute deadline as the original host operation.
    /// Matching IDs do not attest provenance: the trusted caller must obtain the
    /// result from its independently pinned producer. A prepared input is data,
    /// not authorization or proof the consumer will admit it. The existing
    /// consumer independently rechecks its revision, schema, inputs and budget.
    pub fn bind(
        self,
        output: Bound<String>,
        inputs: &mut HashMap<Id, Input>,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(), Error> {
        check(control, deadline)?;
        if &output.node_id != self.producer_node || &output.destination != self.producer_destination
        {
            return Err(Error::SourceMismatch);
        }
        if output.value.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        let Entry::Vacant(entry) = inputs.entry(self.consumer_input.clone()) else {
            return Err(Error::Occupied);
        };
        check(control, deadline)?;
        entry.insert(Input::Text(output.value));
        Ok(())
    }
}
