//! A saved literal the Editor cannot keep opens read-only with its original bytes.
//! It never fails to open and never becomes editable under another spelling.
use lensweft_catalog::{resolve, Choices, Field, FieldType, Kind, Role, ENTRIES};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, ReadOnlyReason, WorkflowDraft},
    Action, Bindings, Date, EditorSession, Id, Input, Node, Scalar, Scope, Variable,
    WorkflowDocument,
};
use serde_json::{json, Value};

const INTEGER: ReadOnlyReason = ReadOnlyReason::UnsupportedV1("Integer literal");
const SPELLING: ReadOnlyReason = ReadOnlyReason::UnsupportedV1("number literal spelling");

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn node(name: &str, action: &str, version: u32, bindings: Bindings) -> Option<Node> {
    Some(Node::Action {
        id: id(name),
        action: Action::catalog(action, version, bindings).ok()?,
    })
}

fn wire(body: Vec<Node>, variables: Vec<Variable>) -> Option<Value> {
    let document = WorkflowDocument::with_variables(id("flow"), 1, body, variables).ok()?;
    let bytes = WorkflowDraft::new("Flow", EditorSession::new(document))
        .to_bytes()
        .unwrap();
    Some(serde_json::from_slice(&bytes).unwrap())
}

fn scalar(ty: &FieldType) -> Option<Scalar> {
    Some(match ty {
        FieldType::Text => Scalar::Text,
        FieldType::Integer => Scalar::Integer,
        FieldType::Boolean => Scalar::Boolean,
        FieldType::Date => Scalar::Date,
        FieldType::JSON => Scalar::Json,
        FieldType::List => Scalar::List,
        _ => return None,
    })
}

/// One complete saved step per Catalog action, after a Split that supplies `parts`.
fn step(action: &str, version: u32) -> Option<Value> {
    let Kind::Action(descriptor) = &resolve(action, Some(version)).ok()?.kind else {
        return None;
    };
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut variables = vec![Variable {
        id: id("parts"),
        name: "parts".into(),
        ty: Scalar::List,
        scope: Scope::Local,
    }];
    for Field {
        key: name,
        role,
        ty,
        choices,
        ..
    } in descriptor.fields.iter().filter(|field| field.required)
    {
        if *role == Role::Output {
            let out = format!("out_{name}");
            variables.push(Variable {
                id: id(&out),
                name: out.clone(),
                ty: scalar(ty)?,
                scope: Scope::Output,
            });
            outputs.push(((*name).to_owned(), id(&out)));
            continue;
        }
        let input = match (ty, choices) {
            (FieldType::Integer, _) => Input::Integer(7),
            (FieldType::Boolean, _) => Input::Boolean(true),
            (FieldType::Date, _) => Input::Date(Date::from_wire("2024-02-29").unwrap()),
            (FieldType::List, _) => Input::Variable(id("parts")),
            (FieldType::Text, Choices::Known(choices)) => Input::Text(choices[0].into()),
            (FieldType::Text, _) if *name == "unit" => Input::Text("days".into()),
            (FieldType::Text, _) => Input::Text("a".into()),
            _ => return None,
        };
        inputs.push(((*name).to_owned(), input));
    }
    let bindings = Bindings {
        inputs: inputs.into_iter().collect(),
        outputs: outputs.into_iter().collect(),
    };
    let split = Bindings {
        inputs: [
            ("text".into(), Input::Text("a,b".into())),
            ("delimiter".into(), Input::Text(",".into())),
        ]
        .into(),
        outputs: [("parts".into(), id("parts"))].into(),
    };
    wire(
        vec![
            node("split", "text.split", 1, split)?,
            node("step", action, version, bindings)?,
        ],
        variables,
    )
}

fn set(ty: Scalar, value: Input) -> Value {
    let bindings = Bindings {
        inputs: [("value".into(), value)].into(),
        outputs: [("value".into(), id("out"))].into(),
    };
    let out = Variable {
        id: id("out"),
        name: "out".into(),
        ty,
        scope: Scope::Output,
    };
    wire(
        vec![node("step", "var.set", 2, bindings).unwrap()],
        vec![out],
    )
    .unwrap()
}

/// Replace one literal payload with exact JSON text, which `Value` could respell.
fn with_payload(wire: &Value, step: usize, key: &str, payload: &str) -> Vec<u8> {
    let mut wire = wire.clone();
    let slot = wire
        .pointer_mut(&format!("/body/{step}/inputs/{key}/value/value"))
        .unwrap();
    *slot = json!("@payload@");
    let text = wire.to_string();
    assert_eq!(text.matches("\"@payload@\"").count(), 1);
    text.replace("\"@payload@\"", payload).into_bytes()
}

fn held(bytes: &[u8], reason: &ReadOnlyReason, label: &str) {
    match decode(bytes) {
        Ok(OpenedWorkflow::ReadOnly(saved)) => {
            assert_eq!(saved.reason(), reason, "{label}");
            assert_eq!(saved.original_bytes(), bytes, "{label}");
        }
        Ok(OpenedWorkflow::Editable(_)) => panic!("{label}: opened editable"),
        Err(error) => panic!("{label}: failed to open: {error:?}"),
    }
}

fn kept(bytes: &[u8], label: &str) {
    let Ok(OpenedWorkflow::Editable(draft)) = decode(bytes) else {
        panic!("{label}: expected an editable workflow");
    };
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::from_slice::<Value>(bytes).unwrap(),
        "{label}"
    );
}

#[test]
fn every_integer_field_holds_a_literal_it_cannot_keep() {
    let mut covered = Vec::new();
    let mut check = |label: String, wire: &Value, step: usize, key: &str| {
        kept(&with_payload(wire, step, key, "7"), &label);
        for payload in [
            "-0",
            "1.5",
            "7.0",
            "7e0",
            "7E0",
            "9223372036854775808",
            "-9223372036854775809",
            "\"7\"",
            "true",
            "null",
        ] {
            held(
                &with_payload(wire, step, key, payload),
                &INTEGER,
                &format!("{label} = {payload}"),
            );
        }
        covered.push(label);
    };
    for entry in ENTRIES {
        let Some(wire) = step(entry.id, 1) else {
            continue;
        };
        for (key, input) in wire["body"][1]["inputs"].as_object().unwrap() {
            if input["value"]["type"] == "Integer" {
                check(format!("{}.{key}", entry.id), &wire, 1, key);
            }
        }
    }
    let wire = set(Scalar::Integer, Input::Integer(7));
    check("var.set.value".into(), &wire, 0, "value");
    covered.sort();
    assert_eq!(
        covered,
        [
            "date.add.amount",
            "list.get.index",
            "list.slice.count",
            "list.slice.start",
            "number.abs.value",
            "number.add.left",
            "number.add.right",
            "number.clamp.max",
            "number.clamp.min",
            "number.clamp.value",
            "number.compare.left",
            "number.compare.right",
            "number.divide.left",
            "number.divide.right",
            "number.max.left",
            "number.max.right",
            "number.min.left",
            "number.min.right",
            "number.multiply.left",
            "number.multiply.right",
            "number.negate.value",
            "number.remainder.left",
            "number.remainder.right",
            "number.subtract.left",
            "number.subtract.right",
            "text.pad.width",
            "text.repeat.count",
            "text.substring.count",
            "text.substring.start",
            "var.set.value",
        ]
    );
}

#[test]
fn integer_extremes_stay_editable() {
    let wire = set(Scalar::Integer, Input::Integer(7));
    for payload in ["0", "-1", "9223372036854775807", "-9223372036854775808"] {
        kept(&with_payload(&wire, 0, "value", payload), payload);
    }
}

#[test]
fn an_incomplete_integer_literal_is_held() {
    let mut wire = set(Scalar::Integer, Input::Integer(7));
    for typed in [
        json!({"type":"Integer"}),
        json!({"type":"Integer","value":7,"note":1}),
    ] {
        wire["body"][0]["inputs"]["value"]["value"] = typed;
        let bytes = serde_json::to_vec(&wire).unwrap();
        held(&bytes, &INTEGER, &wire.to_string());
    }
}

#[test]
fn a_date_that_is_not_canonical_is_held() {
    let day = Input::Date(Date::from_wire("2024-02-29").unwrap());
    let reason = ReadOnlyReason::UnsupportedV1("date literal");
    let mut steps = vec![("var.set", set(Scalar::Date, day), 0, "value")];
    for (action, key) in [
        ("date.add", "value"),
        ("date.boundary", "value"),
        ("date.compare", "left"),
        ("date.weekday", "value"),
    ] {
        steps.push((action, step(action, 1).unwrap(), 1, key));
    }
    for (label, wire, index, key) in steps {
        kept(&with_payload(&wire, index, key, "\"2024-02-29\""), label);
        for payload in ["2023-02-29", "2024-2-29", "+2024-02-29", "2024-02-29 ", ""] {
            held(
                &with_payload(&wire, index, key, &format!("\"{payload}\"")),
                &reason,
                &format!("{label} = {payload:?}"),
            );
        }
    }
}

#[test]
fn text_and_boolean_payloads_are_kept_exactly() {
    let wire = set(Scalar::Text, Input::Text("a".into()));
    for payload in [
        "\"\"",
        "\"  -0 \\r\\n\\u0000\"",
        "\"Nguo\u{302}\u{300}n 1E3\"",
    ] {
        kept(&with_payload(&wire, 0, "value", payload), payload);
    }
    let wire = set(Scalar::Boolean, Input::Boolean(true));
    for payload in ["true", "false"] {
        kept(&with_payload(&wire, 0, "value", payload), payload);
    }
}

fn tagged(ty: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn authored(action: &str, version: u32, inputs: Value, output: Option<(&str, &str)>) -> Value {
    let (variables, outputs) = match output {
        Some((key, ty)) => (
            json!([{"id":"out","name":"out","type":ty,"scope":"output"}]),
            json!({key:"out"}),
        ),
        None => (json!([]), json!({})),
    };
    json!({
        "schema_version":1,"workflow_id":"flow","name":"Flow","revision":1,
        "resources":[],"subflows":[],"layout":{"orientation":"vertical","positions":{}},
        "variables":variables,
        "body":[{"kind":"action","id":"step","action":action,"version":version,
            "inputs":inputs,"outputs":outputs}]
    })
}

#[test]
fn a_json_number_that_save_would_respell_is_held() {
    for version in [1, 2] {
        let wire = authored(
            "data.extract_json",
            version,
            json!({"value":tagged("JSON", json!(0)),"path":tagged("Text", json!(""))}),
            Some(("value", "JSON")),
        );
        let label = format!("data.extract_json@{version}");
        for payload in ["-0", "1.50", "1e+3", "[9223372036854775808]"] {
            kept(&with_payload(&wire, 0, "value", payload), &label);
        }
        for payload in ["1E3", "1e3", "{\"a\":[1E-3]}"] {
            held(&with_payload(&wire, 0, "value", payload), &SPELLING, &label);
        }
        // Still not a workflow at all, whatever its numbers look like.
        let duplicate = with_payload(&wire, 0, "value", "{\"a\":1E3,\"a\":1}");
        assert!(decode(&duplicate).is_err(), "{label}");
    }
}

#[test]
fn a_duration_the_editor_cannot_keep_is_held() {
    let wait = || json!({"duration":tagged("Duration", json!(5))});
    let confirm = json!({"message":tagged("Text", json!("Go?")),
        "timeout":tagged("Duration", json!(5))});
    for (action, version, key, inputs, output, reason) in [
        (
            "system.wait",
            1,
            "duration",
            wait(),
            None,
            "Wait duration literal",
        ),
        (
            "system.wait",
            2,
            "duration",
            wait(),
            None,
            "Wait milliseconds literal",
        ),
        (
            "system.confirm",
            2,
            "timeout",
            confirm,
            Some(("approved", "Boolean")),
            "Confirm milliseconds literal",
        ),
    ] {
        let label = format!("{action}@{version}");
        let wire = authored(action, version, inputs, output);
        kept(&with_payload(&wire, 0, key, "5"), &label);
        for payload in ["5E0", "5e0", "5.0", "-5"] {
            held(
                &with_payload(&wire, 0, key, payload),
                &ReadOnlyReason::UnsupportedV1(reason),
                &format!("{label} = {payload}"),
            );
        }
    }
}
