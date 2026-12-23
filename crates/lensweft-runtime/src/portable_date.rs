//! Host-invoked, effect-free date.boundary@1 over exactly one pinned draft.
//! The calendar and cooperative budget are inherited from 890502cd.
//! No clock, timezone, grant, workflow scheduler, file access or F5 admission.
pub(crate) mod runtime_v1;
use crate::Bound;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, MonthBoundary, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, MAX_WORKFLOW_BYTES},
    Action, Date, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
pub use runtime_v1::parse_format::{supports_v1_date_pattern, V1_DATE_PATTERNS};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidBinding,
    Unsupported,
    /// The named optional field holds a value this adapter cannot honour.
    UnsupportedOption(&'static str),
    TooLarge,
    StaleRevision,
    Occupied,
    Wait(WaitError),
}

pub struct Request<'a> {
    pub workflow: &'a [u8],
    /// Expected exact revision selected independently by the host.
    pub revision_hash: [u8; 32],
    pub control: &'a WaitControl,
    pub deadline: Deadline,
}

impl Request<'_> {
    fn check(&self) -> Result<(), Error> {
        self.control.check().map_err(Error::Wait)?;
        if self.deadline.remaining().is_zero() {
            return Err(Error::Wait(WaitError::TimedOut));
        }
        Ok(())
    }
}

// Verify the original exact pure action shape plus the owner-approved choice set.
fn verify_descriptor(id: &str, version: u32) -> Result<(), Error> {
    if (id, version) != ("date.boundary", 1) {
        return Err(Error::Unsupported);
    }
    let entry = resolve(id, Some(version)).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    const CHOICES: &[&str] = &[MonthBoundary::Start.wire(), MonthBoundary::End.wire()];
    let expected = [
        (Role::Input, "value", FieldType::Date, Choices::Unspecified),
        (
            Role::Input,
            "which",
            FieldType::Text,
            Choices::Known(CHOICES),
        ),
        (Role::Output, "date", FieldType::Date, Choices::Unspecified),
    ];
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != expected.len()
        || !expected.iter().all(|(role, key, ty, choices)| {
            action.fields.iter().any(|field| {
                field.role == *role
                    && field.key == *key
                    && field.ty == *ty
                    && field.required
                    && field.choices == *choices
            })
        })
    {
        return Err(Error::Unsupported);
    }
    Ok(())
}

// Share the exact civil operation with isolated preparation leaves. No clock.
fn month_boundary(date: Date, which: MonthBoundary) -> Date {
    match which {
        MonthBoundary::Start => date.first_of_month(),
        MonthBoundary::End => date.last_of_month(),
    }
}

/// Keep the literal-only host entry. A reference must use the typed entry below.
pub fn execute(request: Request<'_>, slot: &mut Option<Bound<Date>>) -> Result<(), Error> {
    execute_with_inputs(request, &HashMap::new(), slot)
}

/// Execute one independently pinned Date boundary with exactly its declared
/// Date input, or no input for a literal. The caller supplies an already
/// authorized value, never a file, clock, expression or action grant.
/// Keep the original request deadline; a selected pin does not authorize input.
pub fn execute_with_inputs(
    request: Request<'_>,
    inputs: &HashMap<Id, Input>,
    slot: &mut Option<Bound<Date>>,
) -> Result<(), Error> {
    request.check()?;
    if slot.is_some() {
        return Err(Error::Occupied);
    }
    if request.workflow.len() > MAX_WORKFLOW_BYTES {
        return Err(Error::TooLarge);
    }
    let mut hash = Sha256::new();
    for block in request.workflow.chunks(16384) {
        request.check()?;
        hash.update(block);
    }
    if <[u8; 32]>::from(hash.finalize()) != request.revision_hash {
        return Err(Error::StaleRevision);
    }
    request.check()?;
    let draft = decode(request.workflow);
    request.check()?;
    let Ok(OpenedWorkflow::Editable(draft)) = draft else {
        return Err(Error::InvalidBinding);
    };
    let [Node::Action {
        id,
        action: step @ Action::Catalog(node),
    }] = draft.editor().document().body()
    else {
        return Err(Error::Unsupported);
    };
    verify_descriptor(step.id(), step.version())?;
    let bindings = node.bindings();
    let date = match (bindings.inputs.get("value"), inputs.len()) {
        (Some(Input::Date(date)), 0) => date,
        (Some(Input::Variable(source)), 1) => {
            let Some(Input::Date(date)) = inputs.get(source) else {
                return Err(Error::InvalidBinding);
            };
            date
        }
        _ => return Err(Error::InvalidBinding),
    };
    let Some(Input::Text(which)) = bindings.inputs.get("which") else {
        return Err(Error::InvalidBinding);
    };
    let Some(destination) = bindings.outputs.get("date") else {
        return Err(Error::InvalidBinding);
    };
    let which = MonthBoundary::from_wire(which).ok_or(Error::InvalidBinding)?;
    let value = month_boundary(*date, which);
    let output = Bound {
        node_id: id.clone(),
        destination: destination.clone(),
        value,
    };
    request.check()?;
    *slot = Some(output);
    Ok(())
}
