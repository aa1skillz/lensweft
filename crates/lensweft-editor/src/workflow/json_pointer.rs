//! Owner-approved data.extract_json@2 closed JSON Pointer profile. V1
//! remains opaque Text and does not pass through this evaluator.
use super::{JsonError, JsonLiteral, JsonValue};
use serde_json::Value;

const MAX_POINTER_BYTES: usize = 1024;
const MAX_SEGMENTS: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerError {
    InvalidSyntax,
    TooLarge,
    Missing,
    TypeMismatch,
    InvalidIndex,
    InvalidValue,
}

/// Immutable parsed pointer. Only exact RFC 6901 string escapes are accepted;
/// no URI-fragment, wildcard, expression, append or coercion is interpreted.
pub struct JsonPointer(Vec<String>);

impl JsonPointer {
    pub fn parse(pointer: &str) -> Result<Self, PointerError> {
        if pointer.len() > MAX_POINTER_BYTES {
            return Err(PointerError::TooLarge);
        }
        if pointer.is_empty() {
            return Ok(Self(Vec::new()));
        }
        let rest = pointer
            .strip_prefix('/')
            .ok_or(PointerError::InvalidSyntax)?;
        let mut segments = Vec::new();
        for raw in rest.split('/') {
            if segments.len() == MAX_SEGMENTS {
                return Err(PointerError::TooLarge);
            }
            let mut decoded = String::new();
            let mut chars = raw.chars();
            while let Some(character) = chars.next() {
                if character != '~' {
                    decoded.push(character);
                    continue;
                }
                decoded.push(match chars.next() {
                    Some('0') => '~',
                    Some('1') => '/',
                    _ => return Err(PointerError::InvalidSyntax),
                });
            }
            segments.push(decoded);
        }
        Ok(Self(segments))
    }

    /// Literal admission uses canonical compact bytes, not the incidental
    /// number of spaces previously present in a source editor.
    pub fn check_literal(literal: &JsonLiteral) -> Result<(), PointerError> {
        if literal.compact_wire_bytes() > JsonValue::MAX_BYTES {
            return Err(PointerError::TooLarge);
        }
        Ok(())
    }

    pub fn select_literal(&self, literal: &JsonLiteral) -> Result<JsonValue, PointerError> {
        Self::check_literal(literal)?;
        self.select_projected(literal.as_value())
    }

    pub fn select(&self, source: &JsonValue) -> Result<JsonValue, PointerError> {
        self.select_projected(source.as_value())
    }

    fn select_projected(&self, mut value: &Value) -> Result<JsonValue, PointerError> {
        for segment in &self.0 {
            value = match value {
                Value::Object(map) => map.get(segment).ok_or(PointerError::Missing)?,
                Value::Array(items) => {
                    // Object members may have numeric-looking names, but an
                    // array selector has the closed unsigned decimal grammar.
                    if segment.is_empty()
                        || (segment.len() > 1 && segment.starts_with('0'))
                        || !segment.bytes().all(|byte| byte.is_ascii_digit())
                    {
                        return Err(PointerError::InvalidIndex);
                    }
                    let index = segment
                        .parse::<usize>()
                        .map_err(|_| PointerError::InvalidIndex)?;
                    items.get(index).ok_or(PointerError::Missing)?
                }
                _ => return Err(PointerError::TypeMismatch),
            };
        }
        // Reuse canonical duplicate-aware, bounded JSON representation and
        // preserve number spelling, including integer values beyond f64.
        JsonValue::parse(&value.to_string()).map_err(|error| match error {
            JsonError::TooLarge | JsonError::TooDeep => PointerError::TooLarge,
            JsonError::Invalid => PointerError::InvalidValue,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_pointer_escapes_root_null_and_object_member_identity() {
        let source = JsonValue::parse(
            r#"{"a/b":{"~key":[null,900719925474099312345]},"01":true,"-":false,"":7}"#,
        )
        .unwrap();
        for (pointer, expected) in [
            ("", source.as_value().to_string()),
            ("/a~1b/~0key/0", "null".into()),
            ("/a~1b/~0key/1", "900719925474099312345".into()),
            ("/01", "true".into()),
            ("/-", "false".into()),
            ("/", "7".into()),
        ] {
            assert_eq!(
                JsonPointer::parse(pointer)
                    .unwrap()
                    .select(&source)
                    .unwrap()
                    .as_value()
                    .to_string(),
                expected
            );
        }
    }

    #[test]
    fn malformed_pointer_missing_type_indices_and_bounds_fail_closed() {
        for pointer in ["x", "~/a", "#/a", "/~", "/~2", "/~01/~10/~"] {
            assert!(matches!(
                JsonPointer::parse(pointer),
                Err(PointerError::InvalidSyntax)
            ));
        }
        assert!(matches!(
            JsonPointer::parse(&"/x".repeat(65)),
            Err(PointerError::TooLarge)
        ));
        assert!(matches!(
            JsonPointer::parse(&format!("/{}", "é".repeat(512))),
            Err(PointerError::TooLarge)
        ));
        let array = JsonValue::parse("[null]").unwrap();
        for pointer in [
            "/-",
            "/00",
            "/01",
            "/+0",
            "/-0",
            "/1.0",
            "/",
            "/０",
            "/999999999999999999999999999999999",
        ] {
            assert!(matches!(
                JsonPointer::parse(pointer).unwrap().select(&array),
                Err(PointerError::InvalidIndex)
            ));
        }
        assert!(matches!(
            JsonPointer::parse("/1").unwrap().select(&array),
            Err(PointerError::Missing)
        ));
        assert!(matches!(
            JsonPointer::parse("/0/key").unwrap().select(&array),
            Err(PointerError::TypeMismatch)
        ));
        let literal =
            JsonLiteral::parse(&format!(r#""{}""#, "x".repeat(JsonValue::MAX_BYTES))).unwrap();
        assert_eq!(
            JsonPointer::check_literal(&literal),
            Err(PointerError::TooLarge)
        );
    }
}
