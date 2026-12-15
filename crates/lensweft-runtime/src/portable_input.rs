//! In-memory preparation of one explicit Text edge between existing host calls.
//! No workflow evaluation, implicit coercion, dispatch or grants.

use crate::{portable_text::MAX_TEXT_BYTES, Bound};
use lensweft_editor::{workflow::JsonValue, Date, Id, Input};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use std::{
    borrow::Cow,
    collections::{hash_map::Entry, HashMap},
};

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
    NotJsonString,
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
        self.check_source(&output.node_id, &output.destination, control, deadline)?;
        self.insert_text(Cow::Owned(output.value), inputs, control, deadline)
    }

    /// Prepare Text only from a whole JSON string value. Never select a member,
    /// stringify another JSON type, infer a producer pin, or authorize a caller.
    ///
    /// Use an already approved, independently pinned producer and the original
    /// clock. Keep the prepared input and the downstream result private; the
    /// trusted caller must still revalidate source permission at publication.
    /// The existing consumer is responsible for checking its own exact pin and input.
    pub fn bind_json_string(
        self,
        output: Bound<JsonValue>,
        inputs: &mut HashMap<Id, Input>,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(), Error> {
        self.check_source(&output.node_id, &output.destination, control, deadline)?;
        let text = output
            .value
            .as_value()
            .as_str()
            .ok_or(Error::NotJsonString)?;
        self.insert_text(Cow::Borrowed(text), inputs, control, deadline)
    }

    fn check_source(
        &self,
        node: &Id,
        destination: &Id,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(), Error> {
        check(control, deadline)?;
        if node != self.producer_node || destination != self.producer_destination {
            return Err(Error::SourceMismatch);
        }
        Ok(())
    }

    fn insert_text(
        self,
        value: Cow<'_, str>,
        inputs: &mut HashMap<Id, Input>,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(), Error> {
        if value.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        let Entry::Vacant(entry) = inputs.entry(self.consumer_input.clone()) else {
            return Err(Error::Occupied);
        };
        let value = value.into_owned();
        check(control, deadline)?;
        entry.insert(Input::Text(value));
        Ok(())
    }
}

/// A host-selected edge between two separate approved Date workflows.
/// An ID match is routing data, not proof of a producer pin or permission.
pub struct DateEdge<'a> {
    pub producer_node: &'a Id,
    pub producer_destination: &'a Id,
    pub consumer_input: &'a Id,
}

impl DateEdge<'_> {
    /// Move an already typed Date into a vacant Input without converting it.
    /// The caller must use an independently pinned producer and the original
    /// control and deadline. This does not authorize a consumer, select a
    /// Local, or publish a result; the consumer still checks its own bindings
    /// and pin. On refusal the input map's bindings are unchanged.
    pub fn bind(
        self,
        output: Bound<Date>,
        inputs: &mut HashMap<Id, Input>,
        control: &WaitControl,
        deadline: Deadline,
    ) -> Result<(), Error> {
        check(control, deadline)?;
        if &output.node_id != self.producer_node || &output.destination != self.producer_destination
        {
            return Err(Error::SourceMismatch);
        }
        let Entry::Vacant(entry) = inputs.entry(self.consumer_input.clone()) else {
            return Err(Error::Occupied);
        };
        check(control, deadline)?;
        entry.insert(Input::Date(output.value));
        Ok(())
    }
}
