//! Scoped pure Record<Text> ingress for exactly one text.format@1 consumer.
//! DOT7's current coordinator/visit must authorize the caller separately.
//! This module proves shape and immutable capture identity, not production
//! authority, execution-path availability, or a reusable host Record grant.
use super::{FormatTextV1, TextRecord};
use crate::{
    portable_text::{Error, MAX_TEXT_BYTES},
    runtime_v1::Value,
};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, MAX_WORKFLOW_BYTES},
    Action, Id, Node, WorkflowDocument,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Identity captured by the trusted coordinator, outside persisted bytes.
/// Consumer and input are exact stable IDs, not captions or ordinals.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FormatVisitKey<'a> {
    pub workflow_id: &'a Id,
    pub revision: u64,
    pub revision_hash: [u8; 32],
    pub generation: u64,
    pub consumer: &'a Id,
    pub input: &'a Id,
}

/// Current immutable run/consumer capture supplied by the owning coordinator.
/// The key is a correlation fence, not a permission or self-issued RunVisit.
pub struct FormatCapture<'a> {
    pub key: FormatVisitKey<'a>,
    pub workflow: &'a [u8],
}

/// Explicit typed synthetic fields. Other existing scalar/structured Value
/// variants refuse; this is never a host-generic Record Value.
pub struct SyntheticField<'a> {
    pub key: &'a str,
    pub value: &'a Value,
}

/// Separate provider submission with the exact captured visit identity.
pub struct SyntheticRecordOffer<'a> {
    pub key: FormatVisitKey<'a>,
    pub fields: &'a [SyntheticField<'a>],
}

struct OwnedKey {
    workflow_id: Id,
    revision: u64,
    revision_hash: [u8; 32],
    generation: u64,
    consumer: Id,
    input: Id,
}
impl OwnedKey {
    fn new(key: FormatVisitKey<'_>) -> Self {
        Self {
            workflow_id: key.workflow_id.clone(),
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            consumer: key.consumer.clone(),
            input: key.input.clone(),
        }
    }
    fn matches(&self, key: FormatVisitKey<'_>) -> bool {
        &self.workflow_id == key.workflow_id
            && self.revision == key.revision
            && self.revision_hash == key.revision_hash
            && self.generation == key.generation
            && &self.consumer == key.consumer
            && &self.input == key.input
    }
}

/// Non-Clone, exact one-consumer shape proof. The typed record is not
/// exposed and cannot be reinterpreted as a generic host Record.
pub struct SyntheticFormatInput {
    key: OwnedKey,
    record: TextRecord,
}
/// Pure pending output, not a publication receipt. The coordinator must
/// charge output and validate its live visit before any atomic output commit.
pub struct PendingSyntheticFormatText {
    pub destination: Id,
    pub text: String,
}

fn selected_action<'a>(
    document: &'a WorkflowDocument,
    target: &Id,
    check: &mut impl FnMut() -> Result<(), Error>,
) -> Result<&'a Action, Error> {
    let mut stack = vec![document.body().iter()];
    while let Some(iter) = stack.last_mut() {
        let Some(node) = iter.next() else {
            stack.pop();
            continue;
        };
        check()?;
        if node.id() == target {
            return match node {
                Node::Action { action, .. } => Ok(action),
                _ => Err(Error::InvalidBinding),
            };
        }
        if let Node::If {
            then_body,
            else_body,
            ..
        } = node
        {
            stack.push(else_body.iter());
            stack.push(then_body.iter());
        }
    }
    Err(Error::InvalidBinding)
}

/// Verify exact immutable capture, decode the real Editor document, and
/// borrow just the actual exact consumer. No provider-created declaration,
/// fabricated node, or generic action-kind inference can pass this gate.
fn with_format<T>(
    capture: &FormatCapture<'_>,
    check: &mut impl FnMut() -> Result<(), Error>,
    use_format: impl FnOnce(FormatTextV1<'_>, &mut dyn FnMut() -> Result<(), Error>) -> Result<T, Error>,
) -> Result<T, Error> {
    check()?;
    if capture.workflow.len() > MAX_WORKFLOW_BYTES {
        return Err(Error::TooLarge);
    }
    let mut hash = Sha256::new();
    for chunk in capture.workflow.chunks(16_384) {
        check()?;
        hash.update(chunk);
    }
    check()?;
    if <[u8; 32]>::from(hash.finalize()) != capture.key.revision_hash {
        return Err(Error::StaleRevision);
    }
    let decoded = decode(capture.workflow);
    check()?;
    let Ok(OpenedWorkflow::Editable(draft)) = decoded else {
        return Err(Error::InvalidBinding);
    };
    let document = draft.editor().document();
    if document.id() != capture.key.workflow_id || document.revision() != capture.key.revision {
        return Err(Error::StaleRevision);
    }
    let action = selected_action(document, capture.key.consumer, check)?;
    let variables: HashMap<_, _> = document
        .variables()
        .iter()
        .map(|variable| (&variable.id, variable))
        .collect();
    let format = FormatTextV1::admit(action, &variables)?;
    if format.record_input() != capture.key.input {
        return Err(Error::InvalidBinding);
    }
    check()?;
    use_format(format, check)
}

/// Prepare only the supplied synthetic Text pairs for the exact consumer
/// and declared Input Record. Pair validation occurs before any cloning of
/// unbounded values; duplicate names are refused by the canonical TextRecord.
pub fn admit_synthetic_format_input(
    current: &FormatCapture<'_>,
    offer: &SyntheticRecordOffer<'_>,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<SyntheticFormatInput, Error> {
    check()?;
    if current.key != offer.key {
        return Err(Error::StaleRevision);
    }
    with_format(current, &mut check, |_, check| {
        // There is at most one zero-length key and every other unique key
        // consumes at least one byte, even when every supplied Text is empty.
        if offer.fields.len() > MAX_TEXT_BYTES + 1 {
            return Err(Error::TooLarge);
        }
        let mut bytes = 0usize;
        let mut pairs = Vec::new();
        for field in offer.fields {
            check()?;
            let Value::Text(value) = field.value else {
                return Err(Error::InvalidBinding);
            };
            bytes = bytes
                .checked_add(field.key.len())
                .and_then(|n| n.checked_add(value.len()))
                .ok_or(Error::TooLarge)?;
            if bytes > MAX_TEXT_BYTES {
                return Err(Error::TooLarge);
            }
            pairs.push((field.key.to_owned(), value.clone()));
        }
        let record = TextRecord::from_text_fields(pairs, check)?;
        Ok(SyntheticFormatInput {
            key: OwnedKey::new(current.key),
            record,
        })
    })
}

impl SyntheticFormatInput {
    /// Charge this aggregate once at the owning coordinator's existing run
    /// admission barrier. No generic Value::host_bytes path accepts it.
    pub fn payload_bytes(&self) -> usize {
        self.record.payload_bytes()
    }

    /// Consume the exact one-visit proof after comparing the trusted current
    /// capture again. A referenced template is supplied only by the owning
    /// coordinator's existing admitted Text provider. Never publishes.
    pub fn evaluate<'v>(
        self,
        current: &FormatCapture<'_>,
        read_template: impl FnOnce(&Id) -> Result<&'v str, Error>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<PendingSyntheticFormatText, Error> {
        check()?;
        if !self.key.matches(current.key) {
            return Err(Error::StaleRevision);
        }
        with_format(current, &mut check, |format, check| {
            let text = format.evaluate(read_template, &self.record, check)?;
            Ok(PendingSyntheticFormatText {
                destination: format.destination().clone(),
                text,
            })
        })
    }
}
