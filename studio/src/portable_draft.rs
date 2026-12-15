//! One explicit test of a complete, immutable Text draft. Neither a selected
//! action extracted from a larger workflow nor a source of host input values.
use lensweft_editor::{
    Action, CatalogAction, Id, Input, Node, WorkflowDocument,
    workflow::{OpenedWorkflow, decode},
};
use lensweft_runtime::portable_text::{self, Error, Request};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

// Interactive host limit, deliberately below the editor's outer wire cap.
const MAX_DRAFT_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PreviewError {
    Unsupported,
    NeedsLiteral,
    Invalid,
    TooLarge,
    Stopped,
}

fn step(document: &WorkflowDocument) -> Option<(&Id, &CatalogAction)> {
    let [Node::Action { id, action }] = document.body() else {
        return None;
    };
    match (action.id(), action.version(), action) {
        ("text.trim" | "text.replace" | "text.sanitize_filename", 1, Action::Catalog(node)) => {
            Some((id, node))
        }
        _ => None,
    }
}

/// Shape only. On activation recheck the exact wire, including incomplete
/// literals and input references, rather than trusting the rendered button.
pub(super) fn eligible(document: &WorkflowDocument) -> bool {
    step(document).is_some()
}

/// Return only the UTF-8 byte count of the complete masked result. In
/// particular, Ok(0) is a successful deletion, not a missing output.
pub(super) fn test_literal_draft(bytes: &[u8]) -> Result<usize, PreviewError> {
    let deadline =
        Deadline::after(Duration::from_millis(100)).map_err(|_| PreviewError::Stopped)?;
    test_with_budget(bytes, &StopSignal::default().control(), deadline)
}

fn test_with_budget(
    bytes: &[u8],
    control: &WaitControl,
    deadline: Deadline,
) -> Result<usize, PreviewError> {
    let check = || {
        if control.check().is_err() || deadline.remaining().is_zero() {
            return Err(PreviewError::Stopped);
        }
        Ok(())
    };
    check()?;
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(PreviewError::TooLarge);
    }
    let OpenedWorkflow::Editable(draft) = decode(bytes).map_err(|_| PreviewError::Invalid)? else {
        return Err(PreviewError::Unsupported);
    };
    check()?;
    let (id, action) = step(draft.editor().document()).ok_or(PreviewError::Unsupported)?;
    let bindings = action.bindings();
    if bindings
        .inputs
        .values()
        .any(|v| !matches!(v, Input::Text(_)))
    {
        return Err(PreviewError::NeedsLiteral);
    }
    // Incomplete v1 drafts can be repaired, but not tested. The adapter
    // itself also checks types, limits, descriptor purity and capabilities.
    if action.blank_fields().next().is_some() {
        return Err(PreviewError::Invalid);
    }
    let mut slot = None;
    portable_text::execute(
        Request {
            workflow: bytes,
            revision_hash: Sha256::digest(bytes).into(),
            inputs: &HashMap::new(),
            control,
            deadline,
        },
        &mut slot,
    )
    .map_err(|e| match e {
        Error::Unsupported => PreviewError::Unsupported,
        Error::TooLarge => PreviewError::TooLarge,
        Error::Wait(_) => PreviewError::Stopped,
        _ => PreviewError::Invalid,
    })?;
    let bound = slot.ok_or(PreviewError::Invalid)?;
    if &bound.node_id != id || bindings.outputs.values().next() != Some(&bound.destination) {
        return Err(PreviewError::Invalid);
    }
    check()?;
    Ok(bound.value.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const TRIM: &[u8] = include_bytes!("../../crates/lensweft-runtime/examples/text/trim.lwflow");
    const REPLACE: &[u8] =
        include_bytes!("../../crates/lensweft-runtime/examples/text/replace.lwflow");
    const NAME: &[u8] =
        include_bytes!("../../crates/lensweft-runtime/examples/text/sanitize_filename.lwflow");

    fn run(doc: &Value) -> Result<usize, PreviewError> {
        test_literal_draft(&serde_json::to_vec(doc).unwrap())
    }

    fn literal(value: &str) -> Value {
        json!({"kind":"literal","value":{"type":"Text","value":value}})
    }

    #[test]
    fn exact_draft_produces_only_a_utf8_length_including_zero() {
        assert_eq!(test_literal_draft(TRIM), Ok("Đơn/2026/08".len()));
        assert_eq!(test_literal_draft(NAME), Ok("Đơn_2026_08_.csv".len()));
        let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
        doc["body"][0]["inputs"] = json!({
            "text":literal("a a"),"from":literal(" "),"to":literal("")
        });
        assert_eq!(run(&doc), Ok(2));
        doc["body"][0]["inputs"]["from"] = literal("a a");
        assert_eq!(run(&doc), Ok(0));
        doc["body"][0]["inputs"]["from"] = literal("");
        assert_eq!(run(&doc), Err(PreviewError::Invalid));
    }

    #[test]
    fn refuses_incomplete_and_variable_inputs_without_fallback() {
        assert_eq!(test_literal_draft(REPLACE), Err(PreviewError::NeedsLiteral));
        let mut doc: Value = serde_json::from_slice(TRIM).unwrap();
        doc["body"][0]["inputs"]["text"] = literal(" \t ");
        assert_eq!(run(&doc), Err(PreviewError::Invalid));
        assert_eq!(test_literal_draft(b"{"), Err(PreviewError::Invalid));
    }

    #[test]
    fn never_projects_a_step_out_of_a_larger_or_nested_draft() {
        let mut doc: Value = serde_json::from_slice(TRIM).unwrap();
        let mut second = doc["body"][0].clone();
        second["id"] = json!("next");
        doc["body"].as_array_mut().unwrap().push(second.clone());
        for body in [
            doc["body"].clone(),
            json!([{"kind":"action", "id":"note", "action":"system.log", "version":1,
                "inputs":{"message":literal("draft")}, "outputs":{}}]),
            json!([{"kind":"if", "id":"review", "condition":{"kind":"literal","value":{
                "type":"Boolean", "value":true}}, "then":[second], "else":[]}]),
        ] {
            doc["body"] = body;
            let bytes = serde_json::to_vec(&doc).unwrap();
            let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
                panic!("expected valid draft");
            };
            assert!(!eligible(draft.editor().document()));
            assert_eq!(test_literal_draft(&bytes), Err(PreviewError::Unsupported));
        }
    }

    #[test]
    fn interactive_cap_counts_the_whole_wire_not_just_the_literal() {
        let mut wire = TRIM.to_vec();
        wire.resize(MAX_DRAFT_BYTES, b' ');
        assert_eq!(test_literal_draft(&wire), Ok("Đơn/2026/08".len()));
        wire.push(b' ');
        assert_eq!(test_literal_draft(&wire), Err(PreviewError::TooLarge));
    }

    #[test]
    fn refuses_excess_bytes_expansion_and_overlong_suggestions_without_truncation() {
        use portable_text::MAX_TEXT_BYTES;
        let mut doc: Value = serde_json::from_slice(REPLACE).unwrap();
        let text = "Đ".repeat(MAX_TEXT_BYTES / 2);
        doc["body"][0]["inputs"] = json!({
            "text":literal(&text),"from":literal("Đ"),"to":literal("Đ")
        });
        assert_eq!(run(&doc), Ok(MAX_TEXT_BYTES));
        doc["body"][0]["inputs"]["to"] = literal("Đa");
        assert_eq!(run(&doc), Err(PreviewError::TooLarge));
        doc["body"][0]["inputs"]["text"] = literal(&(text + "a"));
        doc["body"][0]["inputs"]["to"] = literal("");
        assert_eq!(run(&doc), Err(PreviewError::TooLarge));
        let mut doc: Value = serde_json::from_slice(NAME).unwrap();
        doc["body"][0]["inputs"]["text"] = literal(&"🎨".repeat(128));
        assert_eq!(run(&doc), Err(PreviewError::TooLarge));
    }

    #[test]
    fn stopped_action_never_returns_a_count() {
        let stop = StopSignal::default();
        let control = stop.control();
        let deadline = Deadline::after(Duration::from_secs(1)).unwrap();
        stop.stop();
        assert_eq!(
            test_with_budget(TRIM, &control, deadline),
            Err(PreviewError::Stopped)
        );
    }
}
