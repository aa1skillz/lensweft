//! Prepare exact numeric values in authoring drafts, without granting persistence.
//!
//! Catalog field types alone are not Editor storage support. The exact signed
//! Integer preflight can feed the approved typed authoring contracts; Decimal
//! remains a draft lexeme. This module does not persist declarations, change
//! the workflow wire format, or authorize an Action.
use crate::workflow::MAX_WORKFLOW_BYTES;
use lensweft_catalog::{Choices, Field, FieldType, Role};

/// Distinguish an untouched draft from deliberate deletion and typed text.
#[derive(Clone, Copy)]
pub enum NumericEdit<'a> {
    Unchanged,
    Unset,
    Literal(&'a str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NumericError {
    UnsupportedField,
    Required,
    Empty,
    Syntax,
    IntegerRange,
    TooLarge,
}

/// An exact integer plus its original authored bytes (including a negative zero).
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct IntegerDraft<'a> {
    raw: &'a str,
    value: i64,
}

impl<'a> IntegerDraft<'a> {
    pub fn raw(self) -> &'a str {
        self.raw
    }

    pub fn value(self) -> i64 {
        self.value
    }
}

/// A finite base-10 lexeme. No float, rounding, rescaling, or arithmetic policy.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct DecimalDraft<'a> {
    raw: &'a str,
    whole: &'a str,
    fraction: Option<&'a str>,
}

impl<'a> DecimalDraft<'a> {
    pub fn raw(self) -> &'a str {
        self.raw
    }

    pub fn is_negative(self) -> bool {
        self.raw.starts_with('-')
    }

    pub fn integral_digits(self) -> &'a str {
        self.whole
    }

    pub fn fractional_digits(self) -> Option<&'a str> {
        self.fraction
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum NumericDraft<'a> {
    Unchanged,
    Unset,
    Integer(IntegerDraft<'a>),
    Decimal(DecimalDraft<'a>),
}

impl std::fmt::Debug for NumericDraft<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Do not log uncommitted draft contents.
        f.write_str(match self {
            Self::Unchanged => "Unchanged",
            Self::Unset => "Unset",
            Self::Integer(_) => "Integer([redacted])",
            Self::Decimal(_) => "Decimal([redacted])",
        })
    }
}

/// Exact signed base-ten lexeme for the directed Set v2 scalar editor.
pub fn prepare_set_scalar_integer_draft<'a>(
    field: &Field,
    raw: &'a str,
) -> Result<IntegerDraft<'a>, NumericError> {
    let [value, _] = crate::set_variable_scalar_fields().ok_or(NumericError::UnsupportedField)?;
    if !std::ptr::eq(value, field) {
        return Err(NumericError::UnsupportedField);
    }
    integer_draft(raw)
}

fn integer_draft(raw: &str) -> Result<IntegerDraft<'_>, NumericError> {
    if raw.is_empty() {
        return Err(NumericError::Empty);
    }
    if raw.len() > MAX_WORKFLOW_BYTES {
        return Err(NumericError::TooLarge);
    }
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    if digits.is_empty()
        || (digits.len() > 1 && digits.starts_with('0'))
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(NumericError::Syntax);
    }
    let value = raw.parse().map_err(|_| NumericError::IntegerRange)?;
    Ok(IntegerDraft { raw, value })
}

/// Validate a staged literal or explicit Unset against the directed Catalog
/// field. This is only a local authoring preflight, not an Apply or wire API.
///
/// The draft syntax uses ASCII base ten, optional minus, and no whitespace,
/// grouping, exponent or leading zero padding. Decimal may add a dot and one or
/// more fractional digits; every digit remains unchanged. Any eventual storage
/// or arithmetic profile must independently check its own precision and scale.
pub fn prepare_numeric_draft<'a>(
    field: &Field,
    edit: NumericEdit<'a>,
) -> Result<NumericDraft<'a>, NumericError> {
    if field.role != Role::Input
        || field.choices != Choices::Unspecified
        || !matches!(field.ty, FieldType::Integer | FieldType::Decimal)
    {
        return Err(NumericError::UnsupportedField);
    }

    let raw = match edit {
        NumericEdit::Unchanged => return Ok(NumericDraft::Unchanged),
        NumericEdit::Unset if field.required => return Err(NumericError::Required),
        NumericEdit::Unset => return Ok(NumericDraft::Unset),
        NumericEdit::Literal(raw) => raw,
    };
    if raw.is_empty() {
        return Err(NumericError::Empty);
    }
    // Do not scan or duplicate a draft exceeding the existing workflow budget.
    // This is a preflight ceiling, not a claim that this raw input fits a wire.
    if raw.len() > MAX_WORKFLOW_BYTES {
        return Err(NumericError::TooLarge);
    }
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let integral = |value: &str| {
        !value.is_empty()
            && (value.len() == 1 || !value.starts_with('0'))
            && value.bytes().all(|byte| byte.is_ascii_digit())
    };
    match field.ty {
        FieldType::Integer => integer_draft(raw).map(NumericDraft::Integer),
        FieldType::Decimal => {
            let (whole, fraction) = unsigned
                .split_once('.')
                .map_or((unsigned, None), |(whole, fraction)| {
                    (whole, Some(fraction))
                });
            if !integral(whole)
                || fraction.is_some_and(|digits| {
                    digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit())
                })
            {
                return Err(NumericError::Syntax);
            }
            Ok(NumericDraft::Decimal(DecimalDraft {
                raw,
                whole,
                fraction,
            }))
        }
        _ => Err(NumericError::UnsupportedField),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(ty: FieldType, required: bool) -> Field {
        Field {
            key: "amount",
            role: Role::Input,
            ty,
            required,
            choices: Choices::Unspecified,
        }
    }

    #[test]
    fn integer_bounds_are_exact_and_sign_bytes_are_retained() {
        let field = field(FieldType::Integer, true);
        for (raw, want) in [
            ("-9223372036854775808", i64::MIN),
            ("9223372036854775807", i64::MAX),
            ("9007199254740993", 9007199254740993),
            ("-0", 0),
            ("0", 0),
        ] {
            let NumericDraft::Integer(actual) =
                prepare_numeric_draft(&field, NumericEdit::Literal(raw)).unwrap()
            else {
                panic!("expected integer")
            };
            assert_eq!(actual.value(), want);
            assert_eq!(actual.raw(), raw);
        }
        for raw in ["9223372036854775808", "-9223372036854775809"] {
            assert_eq!(
                prepare_numeric_draft(&field, NumericEdit::Literal(raw)),
                Err(NumericError::IntegerRange)
            );
        }
        assert_eq!(
            prepare_numeric_draft(&field, NumericEdit::Literal("7.0")),
            Err(NumericError::Syntax)
        );
    }

    #[test]
    fn decimal_keeps_negative_zero_scale_and_one_cent_above_two_to_the_53() {
        let field = field(FieldType::Decimal, true);
        for (raw, negative, integral, fractional) in [
            ("9007199254740993.01", false, "9007199254740993", Some("01")),
            ("9007199254740993.02", false, "9007199254740993", Some("02")),
            ("-0.0000", true, "0", Some("0000")),
            ("-10.1700", true, "10", Some("1700")),
            ("0", false, "0", None),
            (
                "10000000000000000000000000000.000000000001",
                false,
                "10000000000000000000000000000",
                Some("000000000001"),
            ),
        ] {
            let NumericDraft::Decimal(actual) =
                prepare_numeric_draft(&field, NumericEdit::Literal(raw)).unwrap()
            else {
                panic!("expected decimal")
            };
            assert_eq!(actual.raw(), raw);
            assert_eq!(actual.is_negative(), negative);
            assert_eq!(actual.integral_digits(), integral);
            assert_eq!(actual.fractional_digits(), fractional);
        }
        assert_ne!(
            prepare_numeric_draft(&field, NumericEdit::Literal("9007199254740993.01")),
            prepare_numeric_draft(&field, NumericEdit::Literal("9007199254740993.02"))
        );
    }

    #[test]
    fn draft_update_is_not_implicit_clear_and_empty_is_not_zero() {
        for ty in [FieldType::Integer, FieldType::Decimal] {
            let required = field(ty, true);
            assert_eq!(
                prepare_numeric_draft(&required, NumericEdit::Unchanged),
                Ok(NumericDraft::Unchanged)
            );
            assert_eq!(
                prepare_numeric_draft(&required, NumericEdit::Unset),
                Err(NumericError::Required)
            );
            let optional = Field {
                required: false,
                ..required
            };
            assert_eq!(
                prepare_numeric_draft(&optional, NumericEdit::Unset),
                Ok(NumericDraft::Unset)
            );
            assert_eq!(
                prepare_numeric_draft(&optional, NumericEdit::Literal("")),
                Err(NumericError::Empty)
            );
            for raw in [
                "-", "+1", " 1", "1\n", "００", "01", "-01", "1_0", "1,0", "1e2", "Infinity",
                "null", "NaN", "false", ".1", "1.", "1..0", "1.-0",
            ] {
                assert_eq!(
                    prepare_numeric_draft(&optional, NumericEdit::Literal(raw)),
                    Err(NumericError::Syntax),
                    "accepted {raw:?}"
                );
            }
            assert_eq!(
                prepare_numeric_draft(
                    &optional,
                    NumericEdit::Literal(&"1".repeat(MAX_WORKFLOW_BYTES + 1))
                ),
                Err(NumericError::TooLarge)
            );
        }
    }

    #[test]
    fn role_type_and_choices_are_checked_before_even_unset() {
        for descriptor in [
            field(FieldType::Text, false),
            field(FieldType::JSON, false),
            field(FieldType::Any, false),
            Field {
                role: Role::Output,
                ..field(FieldType::Integer, false)
            },
            Field {
                choices: Choices::Unconfirmed,
                ..field(FieldType::Decimal, false)
            },
            Field {
                choices: Choices::Known(&["0"]),
                ..field(FieldType::Decimal, false)
            },
        ] {
            for edit in [
                NumericEdit::Unchanged,
                NumericEdit::Unset,
                NumericEdit::Literal("0"),
            ] {
                assert_eq!(
                    prepare_numeric_draft(&descriptor, edit),
                    Err(NumericError::UnsupportedField)
                );
            }
        }
    }

    #[test]
    fn debug_output_is_value_free() {
        let integer = prepare_numeric_draft(
            &field(FieldType::Integer, true),
            NumericEdit::Literal("9135673"),
        )
        .unwrap();
        let decimal = prepare_numeric_draft(
            &field(FieldType::Decimal, true),
            NumericEdit::Literal("-9135673.42"),
        )
        .unwrap();
        assert_eq!(format!("{integer:?}"), "Integer([redacted])");
        assert_eq!(format!("{decimal:?}"), "Decimal([redacted])");
    }
    #[test]
    fn catalog_integer_probe_does_not_unlock_date_add_or_numeric_coercion() {
        use crate::{Action, Bindings, Date, EditError, Id, Input, Scalar, Scope, Variable};
        use lensweft_catalog::{resolve, Kind};

        let entry = resolve("date.add", Some(1)).unwrap();
        let Kind::Action(action) = &entry.kind else {
            panic!("expected action")
        };
        let field = action
            .fields
            .iter()
            .find(|f| f.role == Role::Input && f.key == "amount")
            .unwrap();
        let Ok(NumericDraft::Integer(amount)) =
            prepare_numeric_draft(field, NumericEdit::Literal("-4"))
        else {
            panic!("expected existing Integer descriptor")
        };
        assert_eq!(amount.value(), -4);

        let id = |value: &str| Id::new(value).unwrap();
        let mut binding = Bindings {
            inputs: [
                (
                    "value".into(),
                    Input::Date(Date::from_wire("2026-12-17").unwrap()),
                ),
                ("unit".into(), Input::Text("opaque".into())),
            ]
            .into(),
            outputs: [("date".into(), id("result"))].into(),
        };
        assert_eq!(
            Action::catalog(entry.id, 1, binding.clone()),
            Err(EditError::InvalidBinding)
        );
        for value in [
            Input::Text(amount.raw().to_owned()),
            Input::Json(crate::workflow::JsonLiteral::parse(amount.raw()).unwrap()),
            Input::Variable(id("text_input")),
        ] {
            binding.inputs.insert("amount".into(), value);
            assert_eq!(
                Action::catalog(entry.id, 1, binding.clone()),
                Err(EditError::InvalidBinding)
            );
        }
        let text = Variable {
            id: id("text_input"),
            name: "Amount".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        };
        assert_eq!(
            text.validate_reference(field),
            Err(EditError::InvalidBinding)
        );

        let actual = Action::catalog(
            "system.log",
            1,
            Bindings {
                inputs: [("message".into(), Input::Text("0007".into()))].into(),
                ..Bindings::default()
            },
        )
        .unwrap();
        assert_eq!(
            actual,
            Action::Log {
                message: "0007".into()
            }
        );
    }

    #[test]
    fn workflow_v1_roundtrips_canonical_integer_and_still_declines_decimal() {
        use crate::workflow::{decode, OpenedWorkflow, ReadOnlyReason};
        use crate::{Id, Scalar, Scope, Variable};
        let mut doc = serde_json::json!({
            "schema_version": 1, "workflow_id": "flow", "name": "Synthetic", "revision": 7,
            "resources": [], "subflows": [], "layout": { "positions": {} }, "body": [],
            "variables": [{"id": "x", "name": "X", "scope": "input", "type": "Text"}],
        });
        let decode_doc = |doc: &serde_json::Value| decode(&serde_json::to_vec(doc).unwrap());
        assert!(matches!(decode_doc(&doc), Ok(OpenedWorkflow::Editable(_))));

        doc["variables"][0]["type"] = "Integer".into();
        let Ok(OpenedWorkflow::Editable(draft)) = decode_doc(&doc) else {
            panic!("the approved Integer Workflow Input must be editable");
        };
        assert_eq!(
            draft.editor().document().variables(),
            &[Variable {
                id: Id::new("x").unwrap(),
                name: "X".into(),
                ty: Scalar::Integer,
                scope: Scope::Input,
            }]
        );
        let saved = draft.to_bytes().unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&saved).unwrap(),
            doc
        );
        let Ok(OpenedWorkflow::Editable(reopened)) = decode(&saved) else {
            panic!("the authored Integer input must reopen as editable");
        };
        assert_eq!(reopened.editor().document(), draft.editor().document());
        assert_eq!(reopened.to_bytes().unwrap(), saved);

        for scope in ["local", "output"] {
            doc["variables"][0]["scope"] = scope.into();
            let Ok(OpenedWorkflow::Editable(integer)) = decode_doc(&doc) else {
                panic!("Integer {scope}")
            };
            let bytes = integer.to_bytes().unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                doc
            );
            let Ok(OpenedWorkflow::Editable(reopened)) = decode(&bytes) else {
                panic!("Integer {scope}")
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
        }
        for (ty, scope) in [
            ("Decimal", "input"),
            ("Decimal", "local"),
            ("Decimal", "output"),
        ] {
            doc["variables"][0]["type"] = ty.into();
            doc["variables"][0]["scope"] = scope.into();
            let original = serde_json::to_vec(&doc).unwrap();
            let Ok(OpenedWorkflow::ReadOnly(saved)) = decode(&original) else {
                panic!("{ty} {scope} must remain unsupported and read-only");
            };
            assert_eq!(
                saved.reason(),
                &ReadOnlyReason::UnsupportedV1("variables, resources or subflows"),
                "{ty} {scope}",
            );
            assert_eq!(saved.original_bytes(), original, "{ty} {scope}");
        }
    }
    #[test]
    fn exact_set_scalar_integer_draft_shares_bounds_without_unlocking_any() {
        let [value, destination] = crate::set_variable_scalar_fields().unwrap();
        for (raw, expected) in [
            ("-9223372036854775808", i64::MIN),
            ("9223372036854775807", i64::MAX),
            ("0", 0),
        ] {
            let draft = prepare_set_scalar_integer_draft(value, raw).unwrap();
            assert_eq!((draft.raw(), draft.value()), (raw, expected));
        }
        for bad in ["", "1.5", "1e2", " 1", "true", "01", "9223372036854775808"] {
            assert!(prepare_set_scalar_integer_draft(value, bad).is_err());
        }
        assert!(matches!(
            prepare_set_scalar_integer_draft(destination, "1"),
            Err(NumericError::UnsupportedField)
        ));
        // The generic numeric API must not interpret the descriptor's Any field.
        assert_eq!(
            prepare_numeric_draft(value, NumericEdit::Literal("1")),
            Err(NumericError::UnsupportedField)
        );
    }
}
