//! A host-invoked, terminal business signal for one isolated, pinned action.
//! No retry, queue transition, persisted evidence or authority to clear effects.

pub mod authoring;
pub mod host;

pub use crate::portable_text::Request;
use crate::portable_text::MAX_TEXT_BYTES;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Bindings, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    time::{Duration, Instant},
};

/// Supplied independently by the trusted host, never read from the draft.
/// Only a standalone evaluation with no preceding effects is supported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Context {
    Isolated,
    Unknown,
    Unresolved,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Refusal {
    UnverifiedEffects,
    Unsupported,
    StaleRevision,
    InvalidBinding,
    BlankCode,
    TooLarge,
    Wait(WaitError),
}

/// A signal is a business exception, not a successful workflow step.
/// Refusal is not a business exception and must not fail an item as one.
#[must_use]
#[derive(Debug, Eq, PartialEq)]
pub enum Outcome {
    Raised(BusinessException),
    Refused(Refusal),
}

/// No raw message, code, document ID or node label crosses the boundary.
/// The private fingerprint permits exact host-side classification, not logging.
#[derive(Eq, PartialEq)]
pub struct BusinessException {
    fingerprint: [u8; 32],
    message_supplied: bool,
}

impl BusinessException {
    /// Compare a host-known code without exposing untrusted text or a digest.
    pub fn matches_code(&self, code: &str) -> bool {
        code.len() <= MAX_TEXT_BYTES && self.fingerprint == <[u8; 32]>::from(Sha256::digest(code))
    }

    /// An explicit empty message is still supplied. All content is discarded.
    pub fn message_supplied(&self) -> bool {
        self.message_supplied
    }
}

impl fmt::Debug for BusinessException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BusinessException(<redacted>)")
    }
}

/// Recognize exactly queue.raise_business@1; never dispatch other actions.
pub fn execute(request: Request<'_>, context: Context) -> Outcome {
    match evaluate(request, context) {
        Ok(signal) => Outcome::Raised(signal),
        Err(why) => Outcome::Refused(why),
    }
}

/// The first failed typed binding, identified only by fixed catalog field.
/// No document identity, variable name, supplied value, source bytes or hash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BindingIssue {
    InputCountMismatch,
    MissingCode,
    MissingHostInput(authoring::Field),
    NotText(authoring::Field),
    TooLarge(authoring::Field),
    BlankCode,
}

#[derive(Debug, Eq, PartialEq)]
pub struct CheckError {
    pub reason: Refusal,
    /// Absent on failed controls, provenance, isolation or standalone shape.
    pub issue: Option<BindingIssue>,
}

impl From<Refusal> for CheckError {
    fn from(reason: Refusal) -> Self {
        Self {
            reason,
            issue: None,
        }
    }
}

/// Check existing trusted input bindings against the exact independently
/// selected workflow, without creating a Run or a business signal.
/// Only the already-authorized private host should use these diagnostics;
/// the outward handoff still returns only masked terminal states.
/// A separate veto can suppress diagnostics, not admit a request.
pub fn check_bindings(
    request: Request<'_>,
    context: Context,
    veto: &WaitControl,
) -> Result<(), CheckError> {
    check_bindings_for_handoff(request, context, veto).map(|_| ())
}

/// One checked request with the same borrowed pin, inputs and controls under
/// the absolute deadline selected before preflight. It is not a Run, grant,
/// terminal result or proof that the trusted source has observed EOF.
#[must_use]
pub struct CheckedHandoff<'a> {
    request: Request<'a>,
    veto: &'a WaitControl,
}

impl<'a> CheckedHandoff<'a> {
    /// Hand back the original request and veto, with the earlier deadline
    /// still in force. A late interruption is masked, not a binding issue.
    /// The caller still owns source supervision and all existing admission
    /// checks, including passing this request to the unchanged host.
    pub fn into_request(self) -> Result<(Request<'a>, &'a WaitControl), host::Aborted> {
        check_live(&self.request, self.request.deadline.expires_at())
            .and_then(|()| self.veto.check().map_err(Refusal::Wait))
            .map_err(|_| host::Aborted)?;
        Ok((self.request, self.veto))
    }
}

/// Validate an independently selected request for an existing authorized
/// host that needs both preflight and the original consuming handoff.
/// Start the single Business cap before preflight; never start a fresh
/// phase budget when transferring the request to the host.
pub fn check_bindings_for_handoff<'a>(
    mut request: Request<'a>,
    context: Context,
    veto: &'a WaitControl,
) -> Result<CheckedHandoff<'a>, CheckError> {
    request.deadline = capped_deadline(request.deadline)?;
    let end = request.deadline.expires_at();
    check_with_guard(&request, context, || {
        check_live(&request, end)?;
        veto.check().map_err(Refusal::Wait)
    })?;
    Ok(CheckedHandoff { request, veto })
}

fn check_with_guard(
    request: &Request<'_>,
    context: Context,
    mut live: impl FnMut() -> Result<(), Refusal>,
) -> Result<(), CheckError> {
    let draft = verified_draft(request, context, &mut live)?;
    let validation = resolve_inputs(&draft, request.inputs).map(|_| ());
    // Recheck even when validation failed, before returning any field detail.
    live()?;
    validation
}

fn capped_deadline(original: Deadline) -> Result<Deadline, Refusal> {
    let cap =
        Deadline::after(Duration::from_secs(30)).map_err(|_| Refusal::Wait(WaitError::TimedOut))?;
    Ok(if original.expires_at() <= cap.expires_at() {
        original
    } else {
        cap
    })
}

fn check_live(request: &Request<'_>, end: Instant) -> Result<(), Refusal> {
    request.control.check().map_err(Refusal::Wait)?;
    if Instant::now() >= end {
        return Err(Refusal::Wait(WaitError::TimedOut));
    }
    Ok(())
}

fn evaluate(request: Request<'_>, context: Context) -> Result<BusinessException, Refusal> {
    let end = capped_deadline(request.deadline)?.expires_at();
    let mut check = || check_live(&request, end);
    let draft = verified_draft(&request, context, &mut check)?;
    let (code, message_supplied) = validate_inputs(&draft, request.inputs)?;
    let signal = BusinessException {
        fingerprint: Sha256::digest(code).into(),
        message_supplied,
    };
    check()?;
    Ok(signal)
}

fn verified_draft(
    request: &Request<'_>,
    context: Context,
    check: &mut impl FnMut() -> Result<(), Refusal>,
) -> Result<WorkflowDraft, Refusal> {
    check()?;
    if context != Context::Isolated {
        return Err(Refusal::UnverifiedEffects);
    }
    if request.workflow.len() > MAX_WORKFLOW_BYTES {
        return Err(Refusal::TooLarge);
    }
    let mut hash = Sha256::new();
    for chunk in request.workflow.chunks(16384) {
        check()?;
        hash.update(chunk);
    }
    if <[u8; 32]>::from(hash.finalize()) != request.revision_hash {
        return Err(Refusal::StaleRevision);
    }
    check()?;
    let decoded = decode(request.workflow);
    check()?;
    match decoded {
        Ok(OpenedWorkflow::Editable(draft)) => Ok(draft),
        _ => Err(Refusal::InvalidBinding),
    }
}

// No revision, authority or completion is derived here. Both the independently
// pinned editor snapshot and decoded EOF bytes use the same shape/binding
// policy. Runtime execution and the handoff keep only the canonical refusal.
fn validate_inputs<'a>(
    draft: &'a WorkflowDraft,
    provided: &'a HashMap<Id, Input>,
) -> Result<(&'a str, bool), Refusal> {
    resolve_inputs(draft, provided).map_err(|failure| failure.reason)
}

fn resolve_inputs<'a>(
    draft: &'a WorkflowDraft,
    provided: &'a HashMap<Id, Input>,
) -> Result<(&'a str, bool), CheckError> {
    use authoring::Field;
    let inputs = &business_bindings(draft)?.inputs;
    // Count distinct referenced inputs (at most two); aliases need one host value.
    let used: HashSet<_> = inputs
        .values()
        .filter_map(|v| match v {
            Input::Variable(id) => Some(id),
            _ => None,
        })
        .collect();
    if used.len() != provided.len() {
        return Err(binding_error(
            Refusal::InvalidBinding,
            BindingIssue::InputCountMismatch,
        ));
    }
    let get = |value: &'a Input, field| {
        let value = match value {
            Input::Variable(id) => provided.get(id).ok_or_else(|| {
                binding_error(
                    Refusal::InvalidBinding,
                    BindingIssue::MissingHostInput(field),
                )
            })?,
            literal => literal,
        };
        bounded_text(value).map_err(|reason| {
            let issue = match reason {
                Refusal::TooLarge => BindingIssue::TooLarge(field),
                _ => BindingIssue::NotText(field),
            };
            binding_error(reason, issue)
        })
    };
    let code = get(
        inputs
            .get("code")
            .ok_or_else(|| binding_error(Refusal::InvalidBinding, BindingIssue::MissingCode))?,
        Field::Code,
    )?;
    let message_supplied = if let Some(value) = inputs.get("message") {
        get(value, Field::Message)?;
        true
    } else {
        false
    };
    nonblank_code(code).map_err(|reason| binding_error(reason, BindingIssue::BlankCode))?;
    Ok((code, message_supplied))
}

fn binding_error(reason: Refusal, issue: BindingIssue) -> CheckError {
    CheckError {
        reason,
        issue: Some(issue),
    }
}

fn business_bindings(draft: &WorkflowDraft) -> Result<&Bindings, Refusal> {
    let [Node::Action {
        action: step @ Action::Catalog(node),
        ..
    }] = draft.editor().document().body()
    else {
        return Err(Refusal::Unsupported);
    };
    validate_descriptor(step.id(), step.version())?;

    // The editor model has already checked scope, type and stable references.
    let bindings = node.bindings();
    let inputs = &bindings.inputs;
    if !bindings.outputs.is_empty()
        || inputs
            .keys()
            .any(|k| !matches!(k.as_str(), "code" | "message"))
    {
        return Err(Refusal::InvalidBinding);
    }
    Ok(bindings)
}

fn bounded_text(value: &Input) -> Result<&str, Refusal> {
    let Input::Text(text) = value else {
        return Err(Refusal::InvalidBinding);
    };
    if text.len() > MAX_TEXT_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(text)
}

fn nonblank_code(code: &str) -> Result<(), Refusal> {
    if code.trim().is_empty() {
        return Err(Refusal::BlankCode);
    }
    Ok(())
}

fn validate_descriptor(key: &str, version: u32) -> Result<(), Refusal> {
    if (key, version) != ("queue.raise_business", 1) {
        return Err(Refusal::Unsupported);
    }
    let entry = resolve(key, Some(version)).map_err(|_| Refusal::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Refusal::Unsupported);
    };
    let field = |name, required| {
        action.fields.iter().any(|f| {
            f.key == name
                && f.required == required
                && f.role == Role::Input
                && f.ty == FieldType::Text
                && f.choices == Choices::Unspecified
        })
    };
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != 2
        || !field("code", true)
        || !field("message", false)
    {
        return Err(Refusal::Unsupported);
    }
    Ok(())
}

#[cfg(test)]
mod check_tests {
    use super::*;
    use lensweft_editor::{Command, EditorSession, InsertionSlot, WorkflowDocument};
    use lensweft_wait::StopSignal;

    #[test]
    fn last_live_check_suppresses_pending_binding_issue() {
        let id = |value| Id::new(value).unwrap();
        let node = Action::catalog(
            "queue.raise_business",
            1,
            Bindings {
                inputs: [
                    ("code".into(), Input::Text("synthetic-valid-code".into())),
                    (
                        "message".into(),
                        Input::Text("x".repeat(MAX_TEXT_BYTES + 1)),
                    ),
                ]
                .into(),
                ..Default::default()
            },
        )
        .unwrap();
        let doc = WorkflowDocument::with_variables(id("synthetic"), 1, vec![], vec![]).unwrap();
        let mut draft = WorkflowDraft::new("Synthetic late control", EditorSession::new(doc));
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("synthetic"),
                    revision: 1,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("synthetic-node"),
                action: node,
            })
            .unwrap();
        let bytes = draft.to_bytes().unwrap();
        assert!(bytes.len() < 16384); // One guarded hash block in this fixture.
        let args = HashMap::new();
        assert_eq!(
            resolve_inputs(&draft, &args).unwrap_err().issue,
            Some(BindingIssue::TooLarge(authoring::Field::Message))
        );
        for (trigger, expected) in [
            ("stop", WaitError::Stopped),
            ("cancel", WaitError::Cancelled),
            ("expire", WaitError::TimedOut),
            ("veto", WaitError::Cancelled),
        ] {
            let stop = StopSignal::default();
            let control = stop.control();
            let veto = StopSignal::default().control();
            let request = Request {
                workflow: &bytes,
                revision_hash: Sha256::digest(&bytes).into(),
                inputs: &args,
                control: &control,
                deadline: Deadline::after(Duration::from_secs(3)).unwrap(),
            };
            let mut end = capped_deadline(request.deadline).unwrap().expires_at();
            let mut checkpoints = 0;
            let result = check_with_guard(&request, Context::Isolated, || {
                checkpoints += 1;
                if checkpoints == 5 {
                    // Deterministically inject at the publication check only,
                    // after start, hashing and before/after bounded decode.
                    match trigger {
                        "stop" => stop.stop(),
                        "cancel" => control.cancel(),
                        "expire" => end = Instant::now(),
                        "veto" => veto.cancel(),
                        _ => unreachable!(),
                    }
                }
                check_live(&request, end)?;
                veto.check().map_err(Refusal::Wait)
            });
            assert_eq!(checkpoints, 5);
            assert_eq!(result, Err(CheckError::from(Refusal::Wait(expected))));
        }
    }
}
