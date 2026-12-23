//! Compatibility sentinels for the action-scoped signed Integer wire.
//! This exercises authored bytes only, not action or Runtime execution.

use lensweft_editor::workflow::{
    decode, OpenedWorkflow, ReadOnlyReason, WorkflowDraft, WorkflowError,
};
use serde_json::{json, Value};

const STUDIO: &[u8] = include_bytes!("fixtures/studio-v1.lwflow");
const ADVANCED: &[u8] = include_bytes!("fixtures/advanced-v1.lwflow");
const FUTURE: &[u8] = include_bytes!("fixtures/future.lwflow");

fn legacy_mixed() -> Value {
    let mut wire: Value = serde_json::from_slice(STUDIO).unwrap();
    wire["variables"] = json!([
        {"id":"parsed","name":"Parsed JSON","type":"JSON","scope":"local"},
        {"id":"extracted","name":"Extracted JSON","type":"JSON","scope":"output"},
        {"id":"date_out","name":"Boundary","type":"Date","scope":"output"},
        {"id":"order_table","name":"Orders","type":"DataTable","scope":"input"},
        {"id":"lookup_key","name":"Key","type":"Record","scope":"input"},
        {"id":"match_record","name":"Result","type":"Record","scope":"output"},
        {"id":"text_out","name":"Assigned text","type":"Text","scope":"local"}
    ]);
    // An embedded object that resembles a typed Integer is still ordinary JSON.
    // Preserve signed decimals and an integer larger than i64 exactly as before.
    let opaque: Value = serde_json::from_str(
        r#"{"typed":{"type":"Integer","value":-3},"precise":9007199254740993123456789,"decimal":-12.3400}"#,
    )
    .unwrap();
    wire["body"].as_array_mut().unwrap().extend([
        json!({"id":"parse","kind":"action","action":"data.parse_json","version":1,
            "inputs":{"text":literal("Text", json!(" -3\n"))},
            "outputs":{"value":"parsed"}}),
        json!({"id":"extract","kind":"action","action":"data.extract_json","version":1,
            "inputs":{"value":literal("JSON", opaque),
                      "path":literal("Text", json!("  opaque route · đường  "))},
            "outputs":{"value":"extracted"}}),
        json!({"id":"boundary","kind":"action","action":"date.boundary","version":1,
            "inputs":{"value":literal("Date", json!("2400-02-29")),
                      "which":literal("Text", json!("end_of_month"))},
            "outputs":{"date":"date_out"}}),
        json!({"id":"lookup","kind":"action","action":"data.lookup","version":1,
            "inputs":{"table":{"kind":"variable","id":"order_table"},
                      "key":{"kind":"variable","id":"lookup_key"}},
            "outputs":{"record":"match_record"}}),
        json!({"id":"assign","kind":"action","action":"var.set","version":1,
            "inputs":{"value":literal("Text", json!("-3"))},
            "outputs":{"value":"text_out"}}),
    ]);
    wire
}

fn literal(kind: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":kind,"value":value}})
}

fn editable(bytes: &[u8], label: &str) -> WorkflowDraft {
    let Ok(OpenedWorkflow::Editable(draft)) = decode(bytes) else {
        panic!("{label}: expected editable legacy workflow");
    };
    draft
}

fn v1_read_only(bytes: &[u8], label: &str) {
    let Ok(OpenedWorkflow::ReadOnly(saved)) = decode(bytes) else {
        panic!("{label}: expected unsupported v1 to remain read-only");
    };
    assert!(
        matches!(saved.reason(), ReadOnlyReason::UnsupportedV1(_)),
        "{label}"
    );
    assert!(
        saved.original_bytes() == bytes,
        "{label}: source bytes changed"
    );
}

#[test]
fn legacy_v1_mixed_numeric_and_typed_bindings_keep_canonical_bytes() {
    let mixed = legacy_mixed();
    let mixed_bytes = serde_json::to_vec(&mixed).unwrap();
    for (label, source) in [("Studio", STUDIO), ("mixed", mixed_bytes.as_slice())] {
        let before: Value = serde_json::from_slice(source).unwrap();
        let draft = editable(source, label);
        let output = draft.to_bytes().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&output).unwrap(),
            before,
            "{label}"
        );
        let reopened = editable(&output, label);
        assert_eq!(
            reopened.editor().document(),
            draft.editor().document(),
            "{label}"
        );
        assert_eq!(reopened.editor().undo_depth(), 0);
        assert!(
            reopened.to_bytes().unwrap() == output,
            "{label}: codec not idempotent"
        );
    }
    assert_eq!(mixed["revision"].to_string(), "9007199254740993");
    let encoded = editable(&mixed_bytes, "mixed").to_bytes().unwrap();
    let text = std::str::from_utf8(&encoded).unwrap();
    assert!(text.contains("9007199254740993123456789"));
    assert!(text.contains("-12.3400"));
}

#[test]
fn legacy_opaque_numeric_defaults_and_future_wire_remain_read_only_verbatim() {
    for (label, bytes, reason) in [
        (
            "legacy arbitrary precision default",
            ADVANCED,
            ReadOnlyReason::UnsupportedV1("variables, resources or subflows"),
        ),
        (
            "future schema",
            FUTURE,
            ReadOnlyReason::UnsupportedSchema(2.into()),
        ),
    ] {
        let Ok(OpenedWorkflow::ReadOnly(saved)) = decode(bytes) else {
            panic!("{label}: must stay read-only");
        };
        assert_eq!(saved.reason(), &reason, "{label}");
        assert!(
            saved.original_bytes() == bytes,
            "{label}: source bytes changed"
        );
    }
}

#[test]
fn signed_integer_literal_never_unlocks_other_action_inputs_or_conditions() {
    let mixed = legacy_mixed();
    editable(&serde_json::to_vec(&mixed).unwrap(), "unmutated control");
    for pointer in [
        "/body/0/condition",
        "/body/0/then/0/inputs/message",
        "/body/1/inputs/text",
        "/body/2/inputs/value",
        "/body/2/inputs/path",
        "/body/3/inputs/value",
        "/body/3/inputs/which",
        "/body/4/inputs/key",
        "/body/5/inputs/value",
    ] {
        for sample in [i64::MIN, -3, 0, i64::MAX] {
            let mut mutated = mixed.clone();
            *mutated.pointer_mut(pointer).unwrap() = literal("Integer", json!(sample));
            v1_read_only(&serde_json::to_vec(&mutated).unwrap(), pointer);
        }
    }
}

#[test]
fn approved_integer_input_does_not_coerce_other_scopes_or_legacy_wire_kinds() {
    let mixed = legacy_mixed();
    for scope in ["input", "local", "output"] {
        let mut mutated = mixed.clone();
        mutated["variables"].as_array_mut().unwrap().push(json!({
            "id":"held_number","name":"Held number","type":"Integer","scope":scope
        }));
        let bytes = serde_json::to_vec(&mutated).unwrap();
        if scope == "input" {
            let saved = editable(&bytes, scope).to_bytes().unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), mutated);
            assert_eq!(editable(&saved, scope).to_bytes().unwrap(), saved);
        } else {
            v1_read_only(&bytes, scope);
        }
    }

    // A new outer kind is not an alternative spelling for a typed literal.
    let mut wrong = mixed.clone();
    wrong["body"][1]["inputs"]["text"] = json!({"kind":"integer","value":-3});
    v1_read_only(
        &serde_json::to_vec(&wrong).unwrap(),
        "unapproved binding kind",
    );

    for (pointer, expected) in [
        (
            "/body/0/condition/value/value",
            "expected a Boolean literal",
        ),
        ("/body/1/inputs/text/value/value", "expected a string"),
        ("/body/3/inputs/value/value/value", "expected a string"),
        ("/revision", "expected a nonnegative integer"),
    ] {
        let mut mutated = mixed.clone();
        *mutated.pointer_mut(pointer).unwrap() = json!(-3);
        assert!(
            matches!(
                decode(&serde_json::to_vec(&mutated).unwrap()),
                Err(WorkflowError::Invalid(actual)) if actual == expected
            ),
            "{pointer}: signed Integer support must not change a legacy wire kind"
        );
    }
}
