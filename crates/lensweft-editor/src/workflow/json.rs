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
    WaitMillisInputs,
    WaitMillisBinding,
    WaitMillisTagged,
    WaitMillisNumber,
    ConfirmInputs,
    ConfirmBinding,
    ConfirmTagged,
    ConfirmNumber,
    RequestInputInputs,
    RequestInputSchemaBinding,
    RequestInputSchemaTagged,
    RequestInputTimeoutBinding,
    RequestInputTimeoutTagged,
    RequestInputTimeoutNumber,
    Literal,
}

pub(super) enum ParseError {
    Workflow(WorkflowError),
    DuplicateObjectKey,
    InexactNumberSpelling,
}

impl ParseError {
    fn into_workflow(self) -> WorkflowError {
        match self {
            Self::Workflow(error) => error,
            Self::DuplicateObjectKey => WorkflowError::Invalid("duplicate JSON object key"),
            Self::InexactNumberSpelling => {
                WorkflowError::Invalid("JSON literal number spelling cannot round trip")
            }
        }
    }
}

impl From<WorkflowError> for ParseError {
    fn from(error: WorkflowError) -> Self {
        Self::Workflow(error)
    }
}

impl From<serde_json::Error> for ParseError {
    fn from(error: serde_json::Error) -> Self {
        Self::Workflow(error.into())
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Value, WorkflowError> {
    parse_with(bytes, Context::General).map_err(ParseError::into_workflow)
}

pub(super) fn parse_workflow(bytes: &[u8]) -> Result<Value, WorkflowError> {
    parse_with(bytes, Context::Root).map_err(ParseError::into_workflow)
}

pub(super) fn parse_literal(bytes: &[u8]) -> Result<Value, ParseError> {
    parse_with(bytes, Context::Literal)
}

fn parse_with(bytes: &[u8], context: Context) -> Result<Value, ParseError> {
    let text = std::str::from_utf8(bytes).map_err(|_| WorkflowError::Invalid("expected UTF-8"))?;
    let raw: &RawValue = serde_json::from_str(text)?;
    parse_value(raw, 0, context)
}

fn parse_value(raw: &RawValue, depth: usize, context: Context) -> Result<Value, ParseError> {
    if depth > MAX_JSON_DEPTH {
        return Err(WorkflowError::TooDeep.into());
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
            let loop_node = context == Context::Node && string_is("kind", "for_each");
            let if_node = context == Context::Node && string_is("kind", "if");
            let extract = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", "data.extract_json")
                && (member_is_number("version", "1") || member_is_number("version", "2"));
            let wait = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", "system.wait")
                && member_is_number("version", "1");
            let wait_millis = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", lensweft_catalog::SYSTEM_WAIT_ID)
                && member_is_number("version", "2");
            let confirm = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", lensweft_catalog::SYSTEM_CONFIRM_ID)
                && member_is_number("version", "2");
            let request_input_v2 = context == Context::Node
                && string_is("kind", "action")
                && string_is("action", lensweft_catalog::SYSTEM_REQUEST_INPUT_ID)
                && member_is_number("version", "2");
            let binding_is_literal = matches!(
                context,
                Context::ExtractBinding
                    | Context::WaitBinding
                    | Context::WaitMillisBinding
                    | Context::ConfirmBinding
                    | Context::RequestInputSchemaBinding
                    | Context::RequestInputTimeoutBinding
            ) && string_is("kind", "literal");
            let tagged_is_json = matches!(
                context,
                Context::ExtractTagged | Context::RequestInputSchemaTagged
            ) && string_is("type", "JSON");
            let tagged_is_duration = matches!(
                context,
                Context::WaitTagged
                    | Context::WaitMillisTagged
                    | Context::ConfirmTagged
                    | Context::RequestInputTimeoutTagged
            ) && string_is("type", "Duration");

            let mut object = Map::new();
            for (key, value) in members.0 {
                if object.contains_key(&key) {
                    return Err(ParseError::DuplicateObjectKey);
                }
                let child = match (context, key.as_str()) {
                    (Context::Literal, _) => Context::Literal,
                    (Context::Root, "body") if v1_root => Context::Body,
                    (Context::Node, "body") if loop_node => Context::Body,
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
                    (Context::Node, "inputs") if wait_millis => Context::WaitMillisInputs,
                    (Context::WaitMillisInputs, "duration") => Context::WaitMillisBinding,
                    (Context::WaitMillisBinding, "value") if binding_is_literal => {
                        Context::WaitMillisTagged
                    }
                    (Context::WaitMillisTagged, "value") if tagged_is_duration => {
                        Context::WaitMillisNumber
                    }
                    (Context::Node, "inputs") if confirm => Context::ConfirmInputs,
                    (Context::ConfirmInputs, "timeout") => Context::ConfirmBinding,
                    (Context::ConfirmBinding, "value") if binding_is_literal => {
                        Context::ConfirmTagged
                    }
                    (Context::ConfirmTagged, "value") if tagged_is_duration => {
                        Context::ConfirmNumber
                    }
                    (Context::Node, "inputs") if request_input_v2 => Context::RequestInputInputs,
                    (Context::RequestInputInputs, "schema") => Context::RequestInputSchemaBinding,
                    (Context::RequestInputInputs, "timeout") => Context::RequestInputTimeoutBinding,
                    (Context::RequestInputSchemaBinding, "value") if binding_is_literal => {
                        Context::RequestInputSchemaTagged
                    }
                    (Context::RequestInputSchemaTagged, "value") if tagged_is_json => {
                        Context::Literal
                    }
                    (Context::RequestInputTimeoutBinding, "value") if binding_is_literal => {
                        Context::RequestInputTimeoutTagged
                    }
                    (Context::RequestInputTimeoutTagged, "value") if tagged_is_duration => {
                        Context::RequestInputTimeoutNumber
                    }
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
                return Err(ParseError::InexactNumberSpelling);
            }
            if context == Context::WaitMillisNumber
                && value
                    .as_number()
                    .is_some_and(|number| number.as_str() != text)
            {
                return Err(
                    WorkflowError::Invalid("inexact Wait milliseconds number spelling").into(),
                );
            }
            if context == Context::ConfirmNumber
                && value
                    .as_number()
                    .is_some_and(|number| number.as_str() != text)
            {
                return Err(
                    WorkflowError::Invalid("inexact Confirm milliseconds number spelling").into(),
                );
            }
            if context == Context::RequestInputTimeoutNumber
                && value
                    .as_number()
                    .is_some_and(|number| number.as_str() != text)
            {
                return Err(WorkflowError::Invalid(
                    "inexact Request Input milliseconds number spelling",
                )
                .into());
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
