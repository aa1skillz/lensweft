//! In-memory transforms for the canonical structured-output subset. The
//! coordinator owns actual workflow admission, source availability, a shared
//! deadline, publication and the run-local value store. This leaf grants none.
use crate::portable_regex::RegexTextV1;
use crate::portable_text::{split_parts, validate_descriptor, Error, Operation, MAX_TEXT_BYTES};

pub(super) const fn regex_sample_pattern_limit() -> usize {
    crate::portable_regex::MAX_PATTERN_BYTES
}
use lensweft_editor::{
    workflow::{JsonError, JsonValue},
    Scalar,
};

#[derive(Clone, Copy)]
pub(super) struct MemoryStructured(Operation);

/// Existing typed results only: a canonical JSON value and ordered Text
/// parts, not coerced generic collections or persisted binding literals.
pub(super) enum StructuredOutput {
    Json(JsonValue),
    ListText(Vec<String>),
}

impl StructuredOutput {
    /// Charge the compact JSON representation or aggregate UTF-8 list
    /// payload before storing. Split separately bounds the number of parts.
    /// Never serialize these values for traces or diagnostics.
    pub(super) fn payload_bytes(&self) -> Result<usize, Error> {
        match self {
            Self::Json(value) => Ok(value.as_value().to_string().len()),
            Self::ListText(parts) => parts.iter().try_fold(0usize, |total, part| {
                total.checked_add(part.len()).ok_or(Error::TooLarge)
            }),
        }
    }
}

impl MemoryStructured {
    /// Match only the approved structured transforms. The
    /// existing canonical descriptor verifier proves exact effect, shape,
    /// version, input keys, output type, and no capabilities.
    pub(super) fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        match validate_descriptor(id, version)? {
            operation @ (Operation::ParseJson | Operation::Split | Operation::Regex) => {
                Ok(Self(operation))
            }
            _ => Err(Error::Unsupported),
        }
    }

    pub(super) fn input_keys(self) -> &'static [&'static str] {
        self.0.keys().0
    }

    pub(super) fn output_key(self) -> &'static str {
        self.0.keys().1
    }

    pub(super) fn output_type(self) -> Scalar {
        match self.0 {
            Operation::ParseJson => Scalar::Json,
            Operation::Split | Operation::Regex => Scalar::List,
            _ => unreachable!("closed structured operation"),
        }
    }

    /// Inputs have already been resolved on the current proven control-flow
    /// path. Check the original budget before/after every bounded transform,
    /// including refusal, and inside the original split walker.
    pub(super) fn execute(
        self,
        inputs: &[&str],
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<StructuredOutput, Error> {
        check()?;
        if inputs.len() != self.input_keys().len() {
            return Err(Error::InvalidBinding);
        }
        if inputs.iter().any(|text| text.len() > MAX_TEXT_BYTES) {
            return Err(Error::TooLarge);
        }
        let pending = match (self.0, inputs) {
            (Operation::ParseJson, [text]) => JsonValue::parse(text)
                .map(StructuredOutput::Json)
                .map_err(|error| match error {
                    JsonError::Invalid => Error::InvalidJson,
                    JsonError::TooDeep => Error::JsonTooDeep,
                    JsonError::TooLarge => Error::TooLarge,
                }),
            (Operation::Split, [text, delimiter]) => {
                split_parts(text, delimiter, &mut check).map(StructuredOutput::ListText)
            }
            (Operation::Regex, [text, pattern]) => RegexTextV1::resolve("text.regex", 1)?
                .execute(text, pattern, &mut check)
                .map(StructuredOutput::ListText),
            _ => Err(Error::InvalidBinding),
        };
        if matches!(pending, Err(Error::Wait(_))) {
            return pending;
        }
        check()?;
        pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portable_text::MAX_SPLIT_PARTS;
    use lensweft_wait::WaitError;

    #[test]
    fn exact_catalog_shapes_and_closed_operation_subset() {
        let json = MemoryStructured::resolve("data.parse_json", 1).unwrap();
        assert_eq!(json.input_keys(), ["text"]);
        assert_eq!(json.output_key(), "value");
        assert_eq!(json.output_type(), Scalar::Json);
        let split = MemoryStructured::resolve("text.split", 1).unwrap();
        assert_eq!(split.input_keys(), ["text", "delimiter"]);
        assert_eq!(split.output_key(), "parts");
        assert_eq!(split.output_type(), Scalar::List);
        let regex = MemoryStructured::resolve("text.regex", 1).unwrap();
        assert_eq!(regex.input_keys(), ["text", "pattern"]);
        assert_eq!(regex.output_key(), "matches");
        assert_eq!(regex.output_type(), Scalar::List);
        for (id, version) in [
            ("text.regex", 2),
            ("data.parse_json", 2),
            ("text.split", 2),
            ("text.trim", 1),
            ("data.extract_json", 1),
            ("data.join", 1),
        ] {
            assert!(matches!(
                MemoryStructured::resolve(id, version),
                Err(Error::Unsupported)
            ));
        }
    }

    #[test]
    fn json_uses_exact_canonical_parser_with_no_coercion() {
        let operation = MemoryStructured::resolve("data.parse_json", 1).unwrap();
        let text = r#" {"name":"Đơn","number":900719925474099312345,"list":[null,true]} "#;
        let expected = JsonValue::parse(text).unwrap();
        let result = operation.execute(&[text], || Ok(())).unwrap();
        assert_eq!(
            result.payload_bytes().unwrap(),
            expected.as_value().to_string().len()
        );
        let StructuredOutput::Json(value) = result else {
            panic!("expected a typed JSON value");
        };
        assert_eq!(value.as_value(), expected.as_value());
        assert!(matches!(
            operation.execute(&[r#"{"k":1,"k":2}"#], || Ok(())),
            Err(Error::InvalidJson)
        ));
        let deeply_nested = format!("{}0{}", "[".repeat(66), "]".repeat(66));
        assert!(matches!(
            operation.execute(&[&deeply_nested], || Ok(())),
            Err(Error::JsonTooDeep)
        ));
        let too_large = " ".repeat(MAX_TEXT_BYTES + 1);
        assert!(matches!(
            operation.execute(&[&too_large], || Ok(())),
            Err(Error::TooLarge)
        ));
        assert!(matches!(
            operation.execute(&[], || Ok(())),
            Err(Error::InvalidBinding)
        ));
    }

    #[test]
    fn split_preserves_order_empty_parts_unicode_and_closed_bounds() {
        let operation = MemoryStructured::resolve("text.split", 1).unwrap();
        let result = operation
            .execute(&["::Đơn::::2026::", "::"], || Ok(()))
            .unwrap();
        assert_eq!(result.payload_bytes().unwrap(), "Đơn2026".len());
        let StructuredOutput::ListText(parts) = result else {
            panic!("expected ordered Text parts");
        };
        assert_eq!(parts, vec!["", "Đơn", "", "2026", ""]);
        assert!(matches!(
            operation.execute(&["a", ""], || Ok(())),
            Err(Error::EmptyDelimiter)
        ));
        let exact_limit = ",".repeat(MAX_SPLIT_PARTS - 1);
        assert!(matches!(
            operation.execute(&[&exact_limit, ","], || Ok(())),
            Ok(StructuredOutput::ListText(parts)) if parts.len() == MAX_SPLIT_PARTS
        ));
        let over_limit = ",".repeat(MAX_SPLIT_PARTS);
        assert!(matches!(
            operation.execute(&[&over_limit, ","], || Ok(())),
            Err(Error::TooManyParts)
        ));
        assert!(matches!(
            operation.execute(&["a"], || Ok(())),
            Err(Error::InvalidBinding)
        ));
    }

    #[test]
    fn current_budget_can_veto_before_or_after_parse_or_mid_split() {
        let json = MemoryStructured::resolve("data.parse_json", 1).unwrap();
        assert!(matches!(
            json.execute(&["null"], || Err(Error::Wait(WaitError::TimedOut))),
            Err(Error::Wait(WaitError::TimedOut))
        ));
        let mut checks = 0;
        assert!(matches!(
            json.execute(&["null"], || {
                checks += 1;
                if checks == 2 {
                    Err(Error::Wait(WaitError::Cancelled))
                } else {
                    Ok(())
                }
            }),
            Err(Error::Wait(WaitError::Cancelled))
        ));
        let split = MemoryStructured::resolve("text.split", 1).unwrap();
        let mut checks = 0;
        assert!(matches!(
            split.execute(&["a,b,c", ","], || {
                checks += 1;
                if checks == 3 {
                    Err(Error::Wait(WaitError::Stopped))
                } else {
                    Ok(())
                }
            }),
            Err(Error::Wait(WaitError::Stopped))
        ));
        assert_eq!(checks, 3);
    }
}
