//! Decode object members before constructing JSON maps, so duplicate keys are
//! errors and arbitrary precision numbers retain their original spelling.

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use super::{WorkflowError, MAX_JSON_DEPTH};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Context {
    General,
    Root,
    Body,
    Node,
    ExtractInputs,
    ExtractBinding,
    ExtractTagged,
    WaitInputs,
    WaitBinding,
    WaitTagged,
    Literal,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Value, WorkflowError> {
    parse_with(bytes, Context::General)
}

pub(super) fn parse_workflow(bytes: &[u8]) -> Result<Value, WorkflowError> {
    parse_with(bytes, Context::Root)
}

pub(super) fn parse_literal(bytes: &[u8]) -> Result<Value, WorkflowError> {
    parse_with(bytes, Context::Literal)
}

fn parse_with(bytes: &[u8], context: Context) -> Result<Value, WorkflowError> {
    let text = std::str::from_utf8(bytes).map_err(|_| WorkflowError::Invalid("expected UTF-8"))?;
    let raw: &RawValue = serde_json::from_str(text)?;
    parse_value(raw, 0, context)
}

fn parse_value(raw: &RawValue, depth: usize, context: Context) -> Result<Value, WorkflowError> {
    if depth > MAX_JSON_DEPTH {
        return Err(WorkflowError::TooDeep);
    }
    let text = raw.get();
    match text.as_bytes()[0] {
        b'{' => {
            let members: Members<'_> = serde_json::from_str(text)?;
            let string_is = |key: &str, expected: &str| {
                members.0.iter().any(|(name, raw)| {
                    name == key
                        && serde_json::from_str::<String>(raw.get())
                            .is_ok_and(|value| value == expected)
                })
            };
            let member_is_number = |expected_key: &str, expected: &str| {
                members
                    .0
                    .iter()
                    .any(|(key, raw)| key == expected_key && raw.get() == expected)
            };
            let v1_root = context == Context::Root && member_is_number("schema_version", "1");
            let if_node = context == Context::Node && string_is("kind", "if");
            let extract = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", "data.extract_json")
                && member_is_number("version", "1");
            let wait = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", "system.wait")
                && member_is_number("version", "1");
            let binding_is_literal =
                matches!(context, Context::ExtractBinding | Context::WaitBinding)
                    && string_is("kind", "literal");
            let tagged_is_json = context == Context::ExtractTagged && string_is("type", "JSON");
            let tagged_is_duration =
                context == Context::WaitTagged && string_is("type", "Duration");

            let mut object = Map::new();
            for (key, value) in members.0 {
                if object.contains_key(&key) {
                    return Err(WorkflowError::Invalid("duplicate JSON object key"));
                }
                let child = match (context, key.as_str()) {
                    (Context::Literal, _) => Context::Literal,
                    (Context::Root, "body") if v1_root => Context::Body,
                    (Context::Node, "then" | "else") if if_node => Context::Body,
                    (Context::Node, "inputs") if extract => Context::ExtractInputs,
                    (Context::ExtractInputs, "value") => Context::ExtractBinding,
                    (Context::ExtractBinding, "value") if binding_is_literal => {
                        Context::ExtractTagged
                    }
                    (Context::ExtractTagged, "value") if tagged_is_json => Context::Literal,
                    (Context::Node, "inputs") if wait => Context::WaitInputs,
                    (Context::WaitInputs, "duration") => Context::WaitBinding,
                    (Context::WaitBinding, "value") if binding_is_literal => Context::WaitTagged,
                    (Context::WaitTagged, "value") if tagged_is_duration => Context::Literal,
                    _ => Context::General,
                };
                object.insert(key, parse_value(value, depth + 1, child)?);
            }
            Ok(Value::Object(object))
        }
        b'[' => {
            let elements: Vec<&RawValue> = serde_json::from_str(text)?;
            let element = match context {
                Context::Body => Context::Node,
                Context::Literal => Context::Literal,
                _ => Context::General,
            };
            let values = elements
                .into_iter()
                .map(|value| parse_value(value, depth + 1, element))
                .collect::<Result<_, _>>()?;
            Ok(Value::Array(values))
        }
        _ => {
            let value: Value = serde_json::from_str(text)?;
            if context == Context::Literal
                && value
                    .as_number()
                    .is_some_and(|number| number.as_str() != text)
            {
                return Err(WorkflowError::Invalid(
                    "JSON literal number spelling cannot round trip",
                ));
            }
            Ok(value)
        }
    }
}

struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Members<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;

        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = Members<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }

        deserializer.deserialize_map(ObjectVisitor)
    }
}
