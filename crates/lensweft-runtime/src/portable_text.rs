//! Host-invoked, effect-free Text-input adapters for one revision-pinned action.
//! These are not a workflow coordinator, a Studio simulation or a grant.
pub mod json_projection;

use crate::Bound;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, JsonError, JsonValue, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Individual Text inputs and complete Text results, measured in UTF-8 bytes.
pub const MAX_TEXT_BYTES: usize = 8192;
/// Bounded host policy, including empty parts; never truncate excess fields.
pub const MAX_SPLIT_PARTS: usize = 256;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    StaleRevision,
    InvalidBinding,
    Unsupported,
    EmptyPattern,
    EmptyFilename,
    EmptyDelimiter,
    TooManyParts,
    InvalidJson,
    JsonTooDeep,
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

/// Input diagnostics contain only fixed descriptor keys, never workflow
/// identifiers, labels, values, paths, hashes or host-provided input names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingIssue {
    Missing(&'static str),
    NotText(&'static str),
    TooLarge(&'static str),
    EmptyPattern,
    UnexpectedInput,
}

#[derive(Debug, Eq, PartialEq)]
pub struct CheckError {
    /// Same coarse refusal as the corresponding execution entry point.
    pub reason: Error,
    /// Affected keys in operation order, then any extra host input. Empty on
    /// a wire, descriptor, revision or budget failure.
    pub issues: Vec<BindingIssue>,
}

impl From<Error> for CheckError {
    fn from(reason: Error) -> Self {
        Self {
            reason,
            issues: Vec::new(),
        }
    }
}

impl Request<'_> {
    fn check(&self) -> Result<(), Error> {
        self.control.check().map_err(Error::Wait)?;
        if self.deadline.remaining().is_zero() {
            return Err(Error::Wait(WaitError::TimedOut));
        }
        Ok(())
    }

    fn decode_pinned(&self) -> Result<WorkflowDraft, Error> {
        self.check()?;
        if self.workflow.len() > MAX_WORKFLOW_BYTES {
            return Err(Error::TooLarge);
        }
        let mut hash = Sha256::new();
        for block in self.workflow.chunks(16384) {
            self.check()?;
            hash.update(block);
        }
        if <[u8; 32]>::from(hash.finalize()) != self.revision_hash {
            return Err(Error::StaleRevision);
        }
        self.check()?;
        // The editor checks IDs, modes, variable scope and output type.
        let workflow = decode(self.workflow);
        self.check()?;
        let Ok(OpenedWorkflow::Editable(draft)) = workflow else {
            return Err(Error::InvalidBinding);
        };
        Ok(draft)
    }
}

struct Step<'a> {
    id: &'a Id,
    destination: &'a Id,
    operation: Operation,
    inputs: BTreeMap<&'static str, &'a str>,
}

fn resolve_step<'a>(
    draft: &'a WorkflowDraft,
    host: &'a HashMap<Id, Input>,
    expected_output: FieldType,
) -> Result<Step<'a>, CheckError> {
    let [Node::Action {
        id,
        action: step @ Action::Catalog(node),
    }] = draft.editor().document().body()
    else {
        return Err(Error::Unsupported.into());
    };
    let operation = validate_descriptor(step.id(), step.version())?;
    if operation.output_type() != expected_output {
        return Err(Error::Unsupported.into());
    }
    let bindings = node.bindings();
    let (input_keys, output_key) = operation.keys();
    if bindings.inputs.len() != input_keys.len() || bindings.outputs.len() != 1 {
        return Err(Error::InvalidBinding.into());
    }
    let destination = bindings
        .outputs
        .get(output_key)
        .ok_or(Error::InvalidBinding)?;
    let mut inputs = BTreeMap::new();
    let mut referenced = HashSet::new();
    let mut supplied = 0;
    let mut issues = Vec::new();
    for &key in input_keys {
        let binding = bindings.inputs.get(key).ok_or(Error::InvalidBinding)?;
        let value = match binding {
            Input::Variable(source) => {
                let first = referenced.insert(source);
                let Some(value) = host.get(source) else {
                    issues.push(BindingIssue::Missing(key));
                    continue;
                };
                supplied += usize::from(first);
                value
            }
            literal => literal,
        };
        match value {
            Input::Text(text) if text.len() > MAX_TEXT_BYTES => {
                issues.push(BindingIssue::TooLarge(key))
            }
            Input::Text(text)
                if operation == Operation::Replace && key == "from" && text.is_empty() =>
            {
                issues.push(BindingIssue::EmptyPattern)
            }
            Input::Text(text) => {
                inputs.insert(key, text.as_str());
            }
            _ => issues.push(BindingIssue::NotText(key)),
        }
    }
    // Count only distinct supplied references. A wrong key can hide a missing
    // one even when the map has the expected length. Never enumerate host data.
    if supplied != host.len() {
        issues.push(BindingIssue::UnexpectedInput);
    }
    if !issues.is_empty() {
        // Preserve execute's precedence: map cardinality first, then lookup,
        // type and size in operation order, then empty Find.
        let reason = if referenced.len() != host.len() {
            Error::InvalidBinding
        } else {
            match issues
                .iter()
                .find(|issue| **issue != BindingIssue::EmptyPattern)
            {
                Some(BindingIssue::TooLarge(_)) => Error::TooLarge,
                Some(_) => Error::InvalidBinding,
                None => Error::EmptyPattern,
            }
        };
        return Err(CheckError { reason, issues });
    }
    Ok(Step {
        id,
        destination,
        operation,
        inputs,
    })
}

/// Check only the pinned input contract. No transform, output slot, grant,
/// editor mutation, or permission to skip checks on a later execution.
pub fn check_bindings(request: Request<'_>) -> Result<(), CheckError> {
    let draft = request.decode_pinned()?;
    let result = resolve_step(&draft, request.inputs, FieldType::Text);
    request.check()?;
    result.map(drop)
}

/// Execute one text.trim@1, text.replace@1 or text.sanitize_filename@1.
/// Only bind complete Text to an empty, exclusively borrowed host slot.
/// Never resolve a path, display or log the result.
pub fn execute(request: Request<'_>, slot: &mut Option<Bound<String>>) -> Result<(), Error> {
    if slot.is_some() {
        request.check()?;
        return Err(Error::Occupied);
    }
    let draft = request.decode_pinned()?;
    let step = resolve_step(&draft, request.inputs, FieldType::Text);
    request.check()?;
    let step = step.map_err(|refusal| refusal.reason)?;
    let get = |key: &str| step.inputs.get(key).copied().ok_or(Error::InvalidBinding);
    let value = match step.operation {
        Operation::Trim => get("text")?.trim().to_owned(),
        Operation::Replace => replace(get("text")?, get("from")?, get("to")?, || request.check())?,
        Operation::SanitizeFilename => sanitize_filename(get("text")?)?,
        Operation::ParseJson | Operation::Split => return Err(Error::Unsupported),
    };
    let result = Bound {
        node_id: step.id.clone(),
        destination: step.destination.clone(),
        value,
    };
    request.check()?;
    *slot = Some(result);
    Ok(())
}

/// Validate bindings and JSON syntax without publishing a result. Execution
/// repeats the check against the current value and exact pinned workflow.
pub fn check_json(request: Request<'_>) -> Result<(), CheckError> {
    parse_json(&request).map(drop)
}

/// Execute only data.parse_json@1. Never stringify or interpret the result.
pub fn execute_json(
    request: Request<'_>,
    slot: &mut Option<Bound<JsonValue>>,
) -> Result<(), Error> {
    if slot.is_some() {
        request.check()?;
        return Err(Error::Occupied);
    }
    let result = parse_json(&request).map_err(|refusal| refusal.reason)?;
    request.check()?;
    *slot = Some(result);
    Ok(())
}

fn parse_json(request: &Request<'_>) -> Result<Bound<JsonValue>, CheckError> {
    let draft = request.decode_pinned()?;
    let step = resolve_step(&draft, request.inputs, FieldType::JSON);
    request.check()?;
    let step = step?;
    if step.operation != Operation::ParseJson {
        return Err(Error::Unsupported.into());
    }
    let text = step.inputs.get("text").ok_or(Error::InvalidBinding)?;
    let value = JsonValue::parse(text);
    request.check()?;
    Ok(Bound {
        node_id: step.id.clone(),
        destination: step.destination.clone(),
        value: value.map_err(|error| match error {
            JsonError::Invalid => Error::InvalidJson,
            JsonError::TooDeep => Error::JsonTooDeep,
            JsonError::TooLarge => Error::TooLarge,
        })?,
    })
}

/// Validate the delimiter and part count as well as the exact input contract.
/// Nothing is published, and execution never treats this as a cached approval.
pub fn check_split(request: Request<'_>) -> Result<(), CheckError> {
    split(&request).map(drop)
}

/// Bind one complete `List<Text>` for text.split@1. Never flatten or log it.
pub fn execute_split(
    request: Request<'_>,
    slot: &mut Option<Bound<Vec<String>>>,
) -> Result<(), Error> {
    if slot.is_some() {
        request.check()?;
        return Err(Error::Occupied);
    }
    let result = split(&request).map_err(|refusal| refusal.reason)?;
    request.check()?;
    *slot = Some(result);
    Ok(())
}

fn split(request: &Request<'_>) -> Result<Bound<Vec<String>>, CheckError> {
    let draft = request.decode_pinned()?;
    let step = resolve_step(&draft, request.inputs, FieldType::List);
    request.check()?;
    let step = step?;
    if step.operation != Operation::Split {
        return Err(Error::Unsupported.into());
    }
    let text = step.inputs.get("text").ok_or(Error::InvalidBinding)?;
    let delimiter = step.inputs.get("delimiter").ok_or(Error::InvalidBinding)?;
    let parts = split_parts(text, delimiter, || request.check());
    request.check()?;
    Ok(Bound {
        node_id: step.id.clone(),
        destination: step.destination.clone(),
        value: parts?,
    })
}

fn split_parts(
    text: &str,
    delimiter: &str,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<String>, Error> {
    if delimiter.is_empty() {
        return Err(Error::EmptyDelimiter);
    }
    // A literal delimiter removes bytes; the aggregate payload cannot exceed
    // the already checked input budget. Separately bound per-part overhead.
    let mut parts = Vec::new();
    for part in text.split(delimiter) {
        check()?;
        if parts.len() == MAX_SPLIT_PARTS {
            return Err(Error::TooManyParts);
        }
        parts.push(part.to_owned());
    }
    Ok(parts)
}

#[test]
fn split_can_be_stopped_between_parts() {
    let mut checks = 0;
    let stopped = split_parts("A::B::C", "::", || {
        checks += 1;
        if checks == 2 {
            Err(Error::Wait(WaitError::Stopped))
        } else {
            Ok(())
        }
    });
    assert_eq!(stopped, Err(Error::Wait(WaitError::Stopped)));
    assert_eq!(checks, 2);
}

// Adding a supported wire operation requires an explicit schema and execution
// arm. An unknown ID or version is never treated as another transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Trim,
    Replace,
    SanitizeFilename,
    ParseJson,
    Split,
}

impl Operation {
    fn output_type(self) -> FieldType {
        match self {
            Self::Trim | Self::Replace | Self::SanitizeFilename => FieldType::Text,
            Self::ParseJson => FieldType::JSON,
            Self::Split => FieldType::List,
        }
    }

    fn keys(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Trim => (&["text"], "text"),
            Self::Replace => (&["text", "from", "to"], "text"),
            Self::SanitizeFilename => (&["text"], "name"),
            Self::ParseJson => (&["text"], "value"),
            Self::Split => (&["text", "delimiter"], "parts"),
        }
    }
}

fn validate_descriptor(id: &str, version: u32) -> Result<Operation, Error> {
    let operation = match (id, version) {
        ("data.parse_json", 1) => Operation::ParseJson,
        ("text.split", 1) => Operation::Split,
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
    let has_field = |role, key: &str, ty: FieldType| {
        action.fields.iter().any(|f| {
            f.role == role
                && f.key == key
                && f.ty == ty
                && f.required
                && f.choices == Choices::Unspecified
        })
    };
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != keys.len() + 1
        || !keys
            .iter()
            .all(|key| has_field(Role::Input, key, FieldType::Text))
        || !has_field(Role::Output, output_key, operation.output_type())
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
        ("data.parse_json", Operation::ParseJson),
        ("text.split", Operation::Split),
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
        "data.extract_json",
        "data.parse_JSON",
        "text.regex",
        "text.Split",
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
