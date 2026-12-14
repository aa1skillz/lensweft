//! Host-invoked, effect-free Text adapters for one revision-pinned action.
//! These are not a workflow coordinator, a Studio simulation or a grant.
use crate::Bound;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, MAX_WORKFLOW_BYTES},
    Action, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Individual Text inputs and the complete result, measured in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 8192;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    StaleRevision,
    InvalidBinding,
    Unsupported,
    EmptyPattern,
    TooLarge,
    Occupied,
    Wait(WaitError),
}

pub struct Request<'a> {
    pub workflow: &'a [u8],
    /// SHA-256 of the exact revision selected independently by the host.
    pub revision_hash: [u8; 32],
    /// Only referenced workflow input IDs, each bound to one Text value.
    pub inputs: &'a HashMap<Id, Input>,
    pub control: &'a WaitControl,
    /// Original absolute action deadline, not a fresh per-phase timeout.
    pub deadline: Deadline,
}

/// Execute exactly one text.trim@1 or text.replace@1. Only bind a complete
/// result to an empty, exclusively borrowed host slot. No display or logging.
pub fn execute(request: Request<'_>, slot: &mut Option<Bound<String>>) -> Result<(), Error> {
    let check = || {
        request.control.check().map_err(Error::Wait)?;
        if request.deadline.remaining().is_zero() {
            return Err(Error::Wait(WaitError::TimedOut));
        }
        Ok(())
    };
    check()?;
    if slot.is_some() {
        return Err(Error::Occupied);
    }
    if request.workflow.len() > MAX_WORKFLOW_BYTES {
        return Err(Error::TooLarge);
    }
    let mut hash = Sha256::new();
    for block in request.workflow.chunks(16384) {
        check()?;
        hash.update(block);
    }
    if <[u8; 32]>::from(hash.finalize()) != request.revision_hash {
        return Err(Error::StaleRevision);
    }
    check()?;
    // The shared decoder checks IDs, modes, variable scope and output type.
    let workflow = decode(request.workflow);
    check()?;
    let Ok(OpenedWorkflow::Editable(draft)) = workflow else {
        return Err(Error::InvalidBinding);
    };
    let [Node::Action {
        id,
        action: step @ Action::Catalog(node),
    }] = draft.editor().document().body()
    else {
        return Err(Error::Unsupported);
    };
    let input_count = validate_descriptor(step)?;
    let bindings = node.bindings();
    if bindings.inputs.len() != input_count || bindings.outputs.len() != 1 {
        return Err(Error::InvalidBinding);
    }
    let destination = bindings.outputs.get("text").ok_or(Error::InvalidBinding)?;
    let mut used = HashSet::new();
    let mut get = |key: &str| {
        let binding = bindings.inputs.get(key).ok_or(Error::InvalidBinding)?;
        let value = match binding {
            Input::Variable(source) => {
                used.insert(source);
                request.inputs.get(source).ok_or(Error::InvalidBinding)?
            }
            literal => literal,
        };
        let Input::Text(text) = value else {
            return Err(Error::InvalidBinding);
        };
        if text.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(text.as_str())
    };
    let text = get("text")?;
    let replacement = if step.id() == "text.replace" {
        Some((get("from")?, get("to")?))
    } else {
        None
    };
    if used.len() != request.inputs.len() {
        return Err(Error::InvalidBinding);
    }

    let value = match replacement {
        Some((from, to)) => replace(text, from, to, check)?,
        None => text.trim().to_owned(),
    };
    let result = Bound {
        node_id: id.clone(),
        destination: destination.clone(),
        value,
    };
    check()?;
    *slot = Some(result);
    Ok(())
}

fn validate_descriptor(step: &Action) -> Result<usize, Error> {
    let keys: &[&str] = match (step.id(), step.version()) {
        ("text.trim", 1) => &["text"],
        ("text.replace", 1) => &["text", "from", "to"],
        _ => return Err(Error::Unsupported),
    };
    let entry = resolve(step.id(), Some(step.version())).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != keys.len() + 1
        || !action.fields.iter().all(|f| {
            f.ty == FieldType::Text
                && f.required
                && f.choices == Choices::Unspecified
                && match f.role {
                    Role::Input => keys.contains(&f.key),
                    Role::Output => f.key == "text",
                    _ => false,
                }
        })
    {
        return Err(Error::Unsupported);
    }

    Ok(keys.len())
}

fn replace(
    text: &str,
    from: &str,
    to: &str,
    check: impl Fn() -> Result<(), Error>,
) -> Result<String, Error> {
    if from.is_empty() {
        return Err(Error::EmptyPattern);
    }
    let mut output = String::new();
    let mut start = 0;
    for (offset, _) in text.match_indices(from) {
        check()?;
        if output.len() + (offset - start) + to.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        output.push_str(&text[start..offset]);
        output.push_str(to);
        start = offset + from.len();
    }
    if output.len() + (text.len() - start) > MAX_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    output.push_str(&text[start..]);
    Ok(output)
}

#[test]
fn replacement_can_be_interrupted_without_finishing_expansion() {
    use std::cell::Cell;
    let matches = Cell::new(0);
    let check = || {
        matches.set(matches.get() + 1);
        if matches.get() == 3 {
            return Err(Error::Wait(WaitError::Stopped));
        }
        Ok(())
    };
    assert_eq!(
        replace("xxxxxxxx", "x", "many", check),
        Err(Error::Wait(WaitError::Stopped))
    );
    assert_eq!(matches.get(), 3);
}
