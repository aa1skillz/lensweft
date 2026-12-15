//! A host-invoked, terminal business signal for one isolated, pinned action.
//! No retry, queue transition, persisted evidence or authority to clear effects.

pub use crate::portable_text::Request;
use crate::portable_text::MAX_TEXT_BYTES;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, MAX_WORKFLOW_BYTES},
    Action, Input, Node,
};
use lensweft_wait::{Deadline, WaitError};
use sha2::{Digest, Sha256};
use std::{fmt, time::Duration};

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

fn evaluate(request: Request<'_>, context: Context) -> Result<BusinessException, Refusal> {
    let cap =
        Deadline::after(Duration::from_secs(30)).map_err(|_| Refusal::Wait(WaitError::TimedOut))?;
    let end = cap.expires_at().min(request.deadline.expires_at());
    let check = || {
        request.control.check().map_err(Refusal::Wait)?;
        if std::time::Instant::now() >= end {
            return Err(Refusal::Wait(WaitError::TimedOut));
        }
        Ok(())
    };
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
    let Ok(OpenedWorkflow::Editable(draft)) = decoded else {
        return Err(Refusal::InvalidBinding);
    };
    let [Node::Action {
        action: step @ Action::Catalog(node),
        ..
    }] = draft.editor().document().body()
    else {
        return Err(Refusal::Unsupported);
    };
    validate_descriptor(step.id(), step.version())?;

    // decode has checked workflow-input scope, type and stable references.
    let bindings = node.bindings();
    let inputs = &bindings.inputs;
    if !bindings.outputs.is_empty()
        || inputs
            .keys()
            .any(|k| !matches!(k.as_str(), "code" | "message"))
    {
        return Err(Refusal::InvalidBinding);
    }
    // Count distinct referenced inputs (at most two); aliases need one host value.
    let used: std::collections::HashSet<_> = inputs
        .values()
        .filter_map(|v| match v {
            Input::Variable(id) => Some(id),
            _ => None,
        })
        .collect();
    if used.len() != request.inputs.len() {
        return Err(Refusal::InvalidBinding);
    }
    let get = |key: &str| {
        let value = match inputs.get(key).ok_or(Refusal::InvalidBinding)? {
            Input::Variable(id) => request.inputs.get(id).ok_or(Refusal::InvalidBinding)?,
            literal => literal,
        };
        let Input::Text(s) = value else {
            return Err(Refusal::InvalidBinding);
        };
        if s.len() > MAX_TEXT_BYTES {
            return Err(Refusal::TooLarge);
        }
        Ok(s.as_str())
    };
    let code = get("code")?;
    let message_supplied = inputs.contains_key("message");
    if message_supplied {
        get("message")?;
    }
    if code.trim().is_empty() {
        return Err(Refusal::BlankCode);
    }
    let signal = BusinessException {
        fingerprint: Sha256::digest(code).into(),
        message_supplied,
    };
    check()?;
    Ok(signal)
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
