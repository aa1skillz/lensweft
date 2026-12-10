//! Decode object members before constructing JSON maps, so duplicate keys are
//! errors and arbitrary precision numbers retain their original spelling.

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use super::{WorkflowError, MAX_JSON_DEPTH};

pub(super) fn parse(bytes: &[u8]) -> Result<Value, WorkflowError> {
    let text = std::str::from_utf8(bytes).map_err(|_| WorkflowError::Invalid("expected UTF-8"))?;
    let raw: &RawValue = serde_json::from_str(text)?;
    parse_value(raw, 0)
}

fn parse_value(raw: &RawValue, depth: usize) -> Result<Value, WorkflowError> {
    if depth > MAX_JSON_DEPTH {
        return Err(WorkflowError::TooDeep);
    }
    let text = raw.get();
    match text.as_bytes()[0] {
        b'{' => {
            let members: Members<'_> = serde_json::from_str(text)?;
            let mut object = Map::new();
            for (key, value) in members.0 {
                if object.contains_key(&key) {
                    return Err(WorkflowError::Invalid("duplicate JSON object key"));
                }
                object.insert(key, parse_value(value, depth + 1)?);
            }
            Ok(Value::Object(object))
        }
        b'[' => {
            let elements: Vec<&RawValue> = serde_json::from_str(text)?;
            let values = elements
                .into_iter()
                .map(|value| parse_value(value, depth + 1))
                .collect::<Result<_, _>>()?;
            Ok(Value::Array(values))
        }
        _ => Ok(serde_json::from_str(text)?),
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
