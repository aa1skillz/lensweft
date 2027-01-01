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

/// An advisory Replace check distinguishes a result that cannot fit from
/// an unresolved draft, stale revision or cancelled check. No data is echoed.
#[derive(Debug, Eq, PartialEq)]
pub enum ReplaceCheckError {
    Preflight(CheckError),
    ResultLimit,
}

/// Check the exact pinned text.replace@1 bindings and projected result length.
/// Does not build the result, bind a slot or authorize a subsequent execution.
/// Each match and the final decision recheck the original action deadline.
pub fn check_replace_result(request: Request<'_>) -> Result<(), ReplaceCheckError> {
    let refusal = |error: Error| ReplaceCheckError::Preflight(error.into());
    let draft = request.decode_pinned().map_err(refusal)?;
    if !matches!(
        draft.editor().document().body(),
        [Node::Action { action: step @ Action::Catalog(_), .. }]
            if (step.id(), step.version()) == ("text.replace", 1)
    ) {
        return Err(refusal(Error::Unsupported));
    }
    let step = resolve_step(&draft, request.inputs, FieldType::Text);
    request.check().map_err(refusal)?;
    let step = step.map_err(ReplaceCheckError::Preflight)?;
    let get = |key: &str| step.inputs.get(key).copied().ok_or(Error::InvalidBinding);
    check_replacement_size(
        get("text").map_err(refusal)?,
        get("from").map_err(refusal)?,
        get("to").map_err(refusal)?,
        || request.check(),
    )
    .map_err(|error| match error {
        Error::TooLarge => ReplaceCheckError::ResultLimit,
        other => refusal(other),
    })
}

// Only the in-memory coordinator can reuse the transform after proving the
// real workflow's scope/order. This is not an alternative public admission API.
#[derive(Clone, Copy)]
pub(crate) struct MemoryText(Operation);

impl MemoryText {
    pub(crate) fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        match validate_descriptor(id, version)? {
            operation @ (Operation::Trim | Operation::Replace | Operation::SanitizeFilename) => {
                Ok(Self(operation))
            }
            _ => Err(Error::Unsupported),
        }
    }

    pub(crate) fn input_keys(self) -> &'static [&'static str] {
        self.0.keys().0
    }

    pub(crate) fn output_key(self) -> &'static str {
        self.0.keys().1
    }

    pub(crate) fn execute(
        self,
        inputs: &[&str],
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<String, Error> {
        check()?;
        if inputs.iter().any(|value| value.len() > MAX_TEXT_BYTES) {
            return Err(Error::TooLarge);
        }
        let pending = match (self.0, inputs) {
            (Operation::Trim, [text]) => Ok(text.trim().to_owned()),
            (Operation::Replace, [text, from, to]) => replace(text, from, to, &check),
            (Operation::SanitizeFilename, [text]) => sanitize_filename(text),
            _ => Err(Error::InvalidBinding),
        };
        if matches!(pending, Err(Error::Wait(_))) {
            return pending;
        }
        check()?;
        pending
    }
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
        Operation::Trim => Ok(get("text")?.trim().to_owned()),
        Operation::Replace => replace(get("text")?, get("from")?, get("to")?, || request.check()),
        Operation::SanitizeFilename => sanitize_filename(get("text")?),
        Operation::ParseJson | Operation::Split | Operation::Regex => {
            return Err(Error::Unsupported)
        }
    };
    let pending = value.map(|value| Bound {
        node_id: step.id.clone(),
        destination: step.destination.clone(),
        value,
    });
    finish_text_execution(pending, slot, || request.check())
}

fn finish_text_execution(
    pending: Result<Bound<String>, Error>,
    slot: &mut Option<Bound<String>>,
    check: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    match pending {
        // A match already observed this specific Wait. Do not replace it
        // with a later Stop, cancellation or expiry from another check.
        Err(error @ Error::Wait(_)) => Err(error),
        pending => {
            // A computed transform refusal is not final until this same
            // commit barrier used for a successful result has been checked.
            check()?;
            *slot = Some(pending?);
            Ok(())
        }
    }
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
    with_split(
        &request,
        |text, delimiter| visit_split_parts(text, delimiter, || request.check(), |_| {}),
        |_, ()| (),
    )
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
    let result = with_split(
        &request,
        |text, delimiter| split_parts(text, delimiter, || request.check()),
        |step, value| Bound {
            node_id: step.id.clone(),
            destination: step.destination.clone(),
            value,
        },
    )
    .map_err(|refusal| refusal.reason)?;
    request.check()?;
    *slot = Some(result);
    Ok(())
}

// Both routes resolve the same pinned step and recheck the same absolute
// budget after walking. Only the execution route builds a Bound result.
fn with_split<Parts, Output>(
    request: &Request<'_>,
    walk: impl FnOnce(&str, &str) -> Result<Parts, Error>,
    finish: impl FnOnce(&Step<'_>, Parts) -> Output,
) -> Result<Output, CheckError> {
    let draft = request.decode_pinned()?;
    let step = resolve_step(&draft, request.inputs, FieldType::List);
    request.check()?;
    let step = step?;
    if step.operation != Operation::Split {
        return Err(Error::Unsupported.into());
    }
    let text = step.inputs.get("text").ok_or(Error::InvalidBinding)?;
    let delimiter = step.inputs.get("delimiter").ok_or(Error::InvalidBinding)?;
    let parts = walk(text, delimiter);
    request.check()?;
    Ok(finish(&step, parts?))
}

pub(crate) fn split_parts(
    text: &str,
    delimiter: &str,
    check: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<String>, Error> {
    let mut parts = Vec::new();
    visit_split_parts(text, delimiter, check, |part| parts.push(part.to_owned()))?;
    Ok(parts)
}

fn visit_split_parts(
    text: &str,
    delimiter: &str,
    mut check: impl FnMut() -> Result<(), Error>,
    mut visit: impl FnMut(&str),
) -> Result<(), Error> {
    if delimiter.is_empty() {
        return Err(Error::EmptyDelimiter);
    }
    // A literal delimiter removes bytes; the aggregate payload cannot exceed
    // the already checked input budget. Separately bound per-part overhead.
    for (index, part) in text.split(delimiter).enumerate() {
        check()?;
        if index == MAX_SPLIT_PARTS {
            return Err(Error::TooManyParts);
        }
        visit(part);
    }
    Ok(())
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

#[test]
fn split_walker_borrows_parts_and_checks_budget_before_overflow() {
    let source = "é🧵".repeat(MAX_SPLIT_PARTS);
    for stop_at_limit in [false, true] {
        let mut checks = 0;
        let mut seen = 0;
        let result = visit_split_parts(
            &source,
            "🧵",
            || {
                checks += 1;
                if stop_at_limit && checks == MAX_SPLIT_PARTS + 1 {
                    Err(Error::Wait(WaitError::Stopped))
                } else {
                    Ok(())
                }
            },
            |part| {
                assert_eq!(part, "é");
                assert_eq!(
                    part.as_ptr(),
                    source.as_ptr().wrapping_add(seen * "é🧵".len())
                );
                seen += 1;
            },
        );
        assert_eq!(checks, MAX_SPLIT_PARTS + 1);
        assert_eq!(seen, MAX_SPLIT_PARTS);
        assert_eq!(
            result,
            Err(if stop_at_limit {
                Error::Wait(WaitError::Stopped)
            } else {
                Error::TooManyParts
            })
        );
    }
}

#[test]
fn split_rechecks_stop_after_walking_before_finalizing_the_result() {
    let wire = include_bytes!("../examples/split.lwflow");
    for (text, expect_overflow) in [
        ("é🧵".to_owned(), false),
        ("🧵".repeat(MAX_SPLIT_PARTS), true),
    ] {
        let inputs = HashMap::from([
            (Id::new("code").unwrap(), Input::Text(text)),
            (Id::new("separator").unwrap(), Input::Text("🧵".into())),
        ]);
        let stop = lensweft_wait::StopSignal::default();
        let request = Request {
            workflow: wire,
            revision_hash: Sha256::digest(wire).into(),
            inputs: &inputs,
            control: &stop.control(),
            deadline: Deadline::after(std::time::Duration::from_secs(5)).unwrap(),
        };
        let result: Result<(), CheckError> = with_split(
            &request,
            |source, delimiter| {
                let observed = visit_split_parts(source, delimiter, || request.check(), |_| {});
                assert_eq!(
                    observed,
                    if expect_overflow {
                        Err(Error::TooManyParts)
                    } else {
                        Ok(())
                    }
                );
                stop.stop();
                observed
            },
            |_, ()| panic!("cannot finalize after Stop"),
        );
        assert_eq!(result, Err(Error::Wait(WaitError::Stopped).into()));
    }
}

// Adding a supported wire operation requires an explicit schema and execution
// arm. An unknown ID or version is never treated as another transformation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Trim,
    Replace,
    SanitizeFilename,
    ParseJson,
    Split,
    Regex,
}

impl Operation {
    pub(crate) fn output_type(self) -> FieldType {
        match self {
            Self::Trim | Self::Replace | Self::SanitizeFilename => FieldType::Text,
            Self::ParseJson => FieldType::JSON,
            Self::Split | Self::Regex => FieldType::List,
        }
    }

    pub(crate) fn keys(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Trim => (&["text"], "text"),
            Self::Replace => (&["text", "from", "to"], "text"),
            Self::SanitizeFilename => (&["text"], "name"),
            Self::ParseJson => (&["text"], "value"),
            Self::Split => (&["text", "delimiter"], "parts"),
            Self::Regex => (&["text", "pattern"], "matches"),
        }
    }
}

pub(crate) fn validate_descriptor(id: &str, version: u32) -> Result<Operation, Error> {
    let operation = match (id, version) {
        ("data.parse_json", 1) => Operation::ParseJson,
        ("text.split", 1) => Operation::Split,
        ("text.regex", 1) => Operation::Regex,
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
/// Pure filename projection of a bounded literal. No paths are opened.
pub fn preview_filename(text: &str) -> Result<String, Error> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    sanitize_filename(text)
}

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
    let mut output = String::new();
    visit_replacement(text, from, to, check, |part| output.push_str(part))?;
    Ok(output)
}

fn check_replacement_size(
    text: &str,
    from: &str,
    to: &str,
    check: impl Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    let pending = visit_replacement(text, from, to, &check, |_| {});
    // Keep the first observed wait refusal. Otherwise Stop, cancellation and
    // expiry still veto both success and a computed result-limit refusal.
    if matches!(pending, Err(Error::Wait(_))) {
        return pending;
    }
    check()?;
    pending
}

/// Visit bounded borrowed pieces in the same literal/non-overlapping order
/// for a check or a real output. Never cache the check or allocate here.
fn visit_replacement(
    text: &str,
    from: &str,
    to: &str,
    check: impl Fn() -> Result<(), Error>,
    mut visit: impl FnMut(&str),
) -> Result<(), Error> {
    if from.is_empty() {
        return Err(Error::EmptyPattern);
    }
    let mut bytes = 0;
    let mut start = 0;
    for (offset, _) in text.match_indices(from) {
        check()?;
        let gap = &text[start..offset];
        bytes += gap.len() + to.len();
        if bytes > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        visit(gap);
        visit(to);
        start = offset + from.len();
    }
    let tail = &text[start..];
    if bytes + tail.len() > MAX_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    visit(tail);
    Ok(())
}

#[test]
fn only_exact_wire_operations_select_an_adapter() {
    for (id, operation) in [
        ("data.parse_json", Operation::ParseJson),
        ("text.split", Operation::Split),
        ("text.regex", Operation::Regex),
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
        "text.format",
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

#[test]
fn replacement_result_check_vetoes_pending_limit_but_preserves_first_wait() {
    use lensweft_wait::StopSignal;
    use std::cell::Cell;
    let exact = "é".repeat(MAX_TEXT_BYTES / 2);

    // The first poll follows the only match, the second follows the suffix
    // calculation (which is already over-budget in the "ab" case).
    for text in ["a", "ab"] {
        for wait in [WaitError::Stopped, WaitError::Cancelled] {
            let stop = StopSignal::default();
            let control = stop.control();
            let polls = Cell::new(0);
            let check = || {
                polls.set(polls.get() + 1);
                if polls.get() == 2 {
                    match wait {
                        WaitError::Stopped => stop.stop(),
                        WaitError::Cancelled => control.cancel(),
                        _ => unreachable!(),
                    }
                }
                control.check().map_err(Error::Wait)
            };
            assert_eq!(
                check_replacement_size(text, "a", &exact, check),
                Err(Error::Wait(wait))
            );
            assert_eq!(polls.get(), 2);
        }
    }

    let stop = StopSignal::default();
    let control = stop.control();
    control.cancel();
    let polls = Cell::new(0);
    let check = || {
        polls.set(polls.get() + 1);
        if polls.get() == 2 {
            stop.stop();
        }
        control.check().map_err(Error::Wait)
    };
    assert_eq!(
        check_replacement_size("ab", "a", &exact, check),
        Err(Error::Wait(WaitError::Cancelled))
    );
    assert_eq!(polls.get(), 1);
}

#[cfg(test)]
fn bind_text_execution_fixture(value: Result<String, Error>) -> Result<Bound<String>, Error> {
    value.map(|value| Bound {
        node_id: Id::new("step").unwrap(),
        destination: Id::new("textOut").unwrap(),
        value,
    })
}

#[test]
fn text_execution_terminal_guard_vetoes_success_and_transform_refusals() {
    use lensweft_wait::StopSignal;
    use std::cell::Cell;

    let exact = "é".repeat(MAX_TEXT_BYTES / 2);
    for wait in [
        None,
        Some(WaitError::Stopped),
        Some(WaitError::Cancelled),
        Some(WaitError::TimedOut),
    ] {
        for (case, pending, error) in [
            (
                "replacement tail overflow",
                replace("ab", "a", &exact, || Ok(())),
                Some(Error::TooLarge),
            ),
            (
                "empty file name suggestion",
                sanitize_filename(". . "),
                Some(Error::EmptyFilename),
            ),
            ("valid replacement", replace("a", "a", "é", || Ok(())), None),
        ] {
            let polls = Cell::new(0);
            let stop = StopSignal::default();
            let control = stop.control();
            let check = || {
                polls.set(polls.get() + 1);
                match wait {
                    Some(WaitError::Stopped) => stop.stop(),
                    Some(WaitError::Cancelled) => control.cancel(),
                    Some(WaitError::TimedOut) => return Err(Error::Wait(WaitError::TimedOut)),
                    _ => {}
                }
                control.check().map_err(Error::Wait)
            };
            let mut slot = None;
            match wait.map(Error::Wait).or(error) {
                Some(error) => {
                    assert_eq!(
                        finish_text_execution(
                            bind_text_execution_fixture(pending),
                            &mut slot,
                            check
                        ),
                        Err(error),
                        "{case}: wrong terminal decision"
                    );
                    assert!(slot.is_none(), "{case}: refusal bound a result");
                }
                None => {
                    finish_text_execution(bind_text_execution_fixture(pending), &mut slot, check)
                        .unwrap();
                    assert_eq!(slot.unwrap().value, "é");
                }
            }
            assert_eq!(
                polls.get(),
                1,
                "{case}: terminal control not checked exactly once"
            );
        }
    }
}

#[test]
fn text_execution_preserves_the_first_wait_without_checking_or_binding_again() {
    let failed = replace("abc", "a", "new", || Err(Error::Wait(WaitError::Cancelled)));
    let mut slot = None;
    assert_eq!(
        finish_text_execution(bind_text_execution_fixture(failed), &mut slot, || {
            panic!("an already observed Wait must not be replaced by a later Stop")
        }),
        Err(Error::Wait(WaitError::Cancelled))
    );
    assert!(slot.is_none());
}
