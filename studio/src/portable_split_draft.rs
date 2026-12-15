//! Studio's explicit, literal-only Split check. This does not participate in F5
//! or in the existing S06 Text command. The result contains no part values.
use super::portable_draft::PreviewError;
use lensweft_editor::{
    Action, CatalogAction, Id, Input, Node, WorkflowDocument,
    workflow::{OpenedWorkflow, decode},
};
use lensweft_runtime::portable_text::{Error, Request, execute_split};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

const MAX_DRAFT_BYTES: usize = 64 * 1024;

fn step(document: &WorkflowDocument) -> Option<(&Id, &CatalogAction)> {
    let [Node::Action { id, action }] = document.body() else {
        return None;
    };
    match (action.id(), action.version(), action) {
        ("text.split", 1, Action::Catalog(node)) => Some((id, node)),
        _ => None,
    }
}

pub(super) fn eligible(document: &WorkflowDocument) -> bool {
    step(document).is_some()
}

pub(super) fn test_literal_split(bytes: &[u8]) -> Result<usize, PreviewError> {
    let deadline =
        Deadline::after(Duration::from_millis(100)).map_err(|_| PreviewError::Stopped)?;
    run(bytes, &StopSignal::default().control(), deadline)
}

fn run(bytes: &[u8], control: &WaitControl, deadline: Deadline) -> Result<usize, PreviewError> {
    let checkpoint = || {
        control.check().map_err(|_| PreviewError::Stopped)?;
        if deadline.remaining().is_zero() {
            return Err(PreviewError::Stopped);
        }
        Ok(())
    };
    checkpoint()?;
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(PreviewError::TooLarge);
    }
    let OpenedWorkflow::Editable(draft) = decode(bytes).map_err(|_| PreviewError::Invalid)? else {
        return Err(PreviewError::Unsupported);
    };
    checkpoint()?;
    let (id, action) = step(draft.editor().document()).ok_or(PreviewError::Unsupported)?;
    let bindings = action.bindings();
    if !bindings
        .inputs
        .values()
        .all(|value| matches!(value, Input::Text(_)))
    {
        return Err(PreviewError::NeedsLiteral);
    }
    let mut slot = None;
    execute_split(
        Request {
            workflow: bytes,
            revision_hash: Sha256::digest(bytes).into(),
            inputs: &HashMap::new(),
            control,
            deadline,
        },
        &mut slot,
    )
    .map_err(|error| match error {
        Error::Unsupported => PreviewError::Unsupported,
        Error::TooLarge | Error::TooManyParts => PreviewError::TooLarge,
        Error::Wait(_) => PreviewError::Stopped,
        _ => PreviewError::Invalid,
    })?;
    let bound = slot.ok_or(PreviewError::Invalid)?;
    if &bound.node_id != id || bindings.outputs.get("parts") != Some(&bound.destination) {
        return Err(PreviewError::Invalid);
    }
    checkpoint()?;
    Ok(bound.value.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn sample() -> Value {
        serde_json::from_slice(include_bytes!("../samples/test-portable-split.lwflow")).unwrap()
    }

    fn literal(s: &str) -> Value {
        json!({"kind":"literal","value":{"type":"Text","value":s}})
    }

    fn check(value: &Value) -> Result<usize, PreviewError> {
        test_literal_split(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn exact_split_reports_a_count_including_empty_parts() {
        let mut draft = sample();
        assert_eq!(check(&draft), Ok(4));
        draft["body"][0]["inputs"]["text"] = literal("");
        assert_eq!(check(&draft), Ok(1));
        draft["body"][0]["inputs"]["text"] = literal("A  B ");
        draft["body"][0]["inputs"]["delimiter"] = literal(" ");
        assert_eq!(check(&draft), Ok(4));
        draft["body"][0]["inputs"]["delimiter"] = literal("");
        assert_eq!(check(&draft), Err(PreviewError::Invalid));
    }

    #[test]
    fn split_refuses_variables_excess_parts_and_oversize_wire() {
        let mut draft = sample();
        draft["body"][0]["inputs"]["text"] = literal(&"/".repeat(255));
        assert_eq!(check(&draft), Ok(256));
        draft["body"][0]["inputs"]["text"] = literal(&"/".repeat(256));
        assert_eq!(check(&draft), Err(PreviewError::TooLarge));
        let variable_fixture =
            include_bytes!("../../crates/lensweft-runtime/examples/split.lwflow");
        assert_eq!(
            test_literal_split(variable_fixture),
            Err(PreviewError::NeedsLiteral)
        );
        assert_eq!(
            test_literal_split(&vec![b' '; MAX_DRAFT_BYTES + 1]),
            Err(PreviewError::TooLarge)
        );
    }

    #[test]
    fn split_refuses_sequences_and_leaves_text_command_unchanged() {
        let mut draft = sample();
        let mut second = draft["body"][0].clone();
        second["id"] = json!("another_step");
        draft["body"].as_array_mut().unwrap().push(second);
        assert_eq!(check(&draft), Err(PreviewError::Unsupported));
        let wire = serde_json::to_vec(&sample()).unwrap();
        assert_eq!(
            super::super::portable_draft::test_literal_draft(&wire),
            Err(PreviewError::Unsupported)
        );
    }
}
