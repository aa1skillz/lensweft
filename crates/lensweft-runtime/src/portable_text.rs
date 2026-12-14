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
    EmptyFilename,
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

/// Execute one text.trim@1, text.replace@1 or text.sanitize_filename@1.
/// Only bind complete Text to an empty, exclusively borrowed host slot.
/// Never resolve a path, display or log the result.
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
    let operation = validate_descriptor(step.id(), step.version())?;
    let bindings = node.bindings();
    let (input_keys, output_key) = operation.keys();
    if bindings.inputs.len() != input_keys.len() || bindings.outputs.len() != 1 {
        return Err(Error::InvalidBinding);
    }
    let destination = bindings
        .outputs
        .get(output_key)
        .ok_or(Error::InvalidBinding)?;
    // A variable may supply several fields. Reject extra host values before
    // computing anything, and resolve each referenced ID in the selected arm.
    let used: HashSet<_> = bindings
        .inputs
        .values()
        .filter_map(|binding| match binding {
            Input::Variable(source) => Some(source),
            _ => None,
        })
        .collect();
    if used.len() != request.inputs.len() {
        return Err(Error::InvalidBinding);
    }
    let get = |key: &str| {
        let binding = bindings.inputs.get(key).ok_or(Error::InvalidBinding)?;
        let value = match binding {
            Input::Variable(source) => request.inputs.get(source).ok_or(Error::InvalidBinding)?,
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
    let value = match operation {
        Operation::Trim => get("text")?.trim().to_owned(),
        Operation::Replace => replace(get("text")?, get("from")?, get("to")?, check)?,
        Operation::SanitizeFilename => sanitize_filename(get("text")?)?,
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

// Adding a supported wire operation requires an explicit schema and execution
// arm. An unknown ID or version is never treated as another transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Trim,
    Replace,
    SanitizeFilename,
}

impl Operation {
    fn keys(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Trim => (&["text"], "text"),
            Self::Replace => (&["text", "from", "to"], "text"),
            Self::SanitizeFilename => (&["text"], "name"),
        }
    }
}

fn validate_descriptor(id: &str, version: u32) -> Result<Operation, Error> {
    let operation = match (id, version) {
        ("text.trim", 1) => Operation::Trim,
        ("text.replace", 1) => Operation::Replace,
        ("text.sanitize_filename", 1) => Operation::SanitizeFilename,
        _ => return Err(Error::Unsupported),
    };
    let entry = resolve(id, Some(version)).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    let (keys, output_key) = operation.keys();
    let has_field = |role, key: &str| {
        action.fields.iter().any(|f| {
            f.role == role
                && f.key == key
                && f.ty == FieldType::Text
                && f.required
                && f.choices == Choices::Unspecified
        })
    };
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != keys.len() + 1
        || !keys.iter().all(|key| has_field(Role::Input, key))
        || !has_field(Role::Output, output_key)
    {
        return Err(Error::Unsupported);
    }

    Ok(operation)
}

// Produce a suggested component only. Keep the reserved stems aligned with
// local/windows.rs, but never use this transform for path admission.
fn sanitize_filename(text: &str) -> Result<String, Error> {
    let mut name: String = text
        .trim_end_matches(['.', ' '])
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    if name.trim().is_empty() {
        return Err(Error::EmptyFilename);
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    {
        name.insert(0, '_');
    }
    // Never truncate, split a surrogate pair or silently lose an extension.
    if name.encode_utf16().count() > 255 {
        return Err(Error::TooLarge);
    }
    Ok(name)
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
fn only_exact_wire_operations_select_an_adapter() {
    for (id, operation) in [
        ("text.trim", Operation::Trim),
        ("text.replace", Operation::Replace),
        ("text.sanitize_filename", Operation::SanitizeFilename),
    ] {
        assert_eq!(validate_descriptor(id, 1), Ok(operation));
        for version in [0, 2, u32::MAX] {
            assert_eq!(validate_descriptor(id, version), Err(Error::Unsupported));
        }
    }
    for id in [
        "text.split",
        "queue.raise_business",
        "system.environment",
        "text.Trim",
        "text.trim ",
        "text.unknown",
    ] {
        assert_eq!(validate_descriptor(id, 1), Err(Error::Unsupported));
    }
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
