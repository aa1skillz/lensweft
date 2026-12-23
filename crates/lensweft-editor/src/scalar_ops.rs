//! Exact approved bounded pure Integer and Boolean contracts. No generic Any.
use crate::{Bindings, EditError, Input};
use lensweft_catalog::{Action, Choices, Effect, FieldType, Role, NUMBER_COMPARE_OPERATORS};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScalarOperation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Abs,
    Min,
    Max,
    Negate,
    Clamp,
    Compare,
    And,
    Or,
    Not,
}

/// Authoring refusal provable from exact literals, without resolving a variable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScalarLiteralRefusal {
    ZeroDivisor,
    ResultOverflow,
    InvertedBounds,
}

impl ScalarOperation {
    pub fn from_identity(id: &str, version: u32) -> Option<Self> {
        if version != 1 {
            return None;
        }
        Some(match id {
            "number.add" => Self::Add,
            "number.subtract" => Self::Subtract,
            "number.multiply" => Self::Multiply,
            "number.divide" => Self::Divide,
            "number.remainder" => Self::Remainder,
            "number.abs" => Self::Abs,
            "number.min" => Self::Min,
            "number.max" => Self::Max,
            "number.negate" => Self::Negate,
            "number.clamp" => Self::Clamp,
            "number.compare" => Self::Compare,
            "boolean.and" => Self::And,
            "boolean.or" => Self::Or,
            "boolean.not" => Self::Not,
            _ => return None,
        })
    }

    pub fn input_keys(self) -> &'static [&'static str] {
        match self {
            Self::Not | Self::Abs | Self::Negate => &["value"],
            Self::Clamp => &["value", "min", "max"],
            Self::Compare => &["left", "right", "operator"],
            _ => &["left", "right"],
        }
    }
    pub fn integer_input(self, key: &str) -> bool {
        match self {
            Self::Compare => matches!(key, "left" | "right"),
            op if op.output_integer() => op.input_keys().contains(&key),
            _ => false,
        }
    }
    pub fn boolean_input(self, key: &str) -> bool {
        matches!(
            (self, key),
            (Self::And | Self::Or, "left" | "right") | (Self::Not, "value")
        )
    }
    pub fn output_integer(self) -> bool {
        matches!(
            self,
            Self::Add
                | Self::Subtract
                | Self::Multiply
                | Self::Divide
                | Self::Remainder
                | Self::Abs
                | Self::Min
                | Self::Max
                | Self::Negate
                | Self::Clamp
        )
    }

    pub fn checked_integer(self, left: i64, right: i64) -> Option<i64> {
        self.checked_integer_operands(&[left, right])
    }

    /// Only exact, already resolved Integer operands in canonical input-key order.
    /// An unsupported arity/operation never becomes a default value.
    pub fn checked_integer_operands(self, operands: &[i64]) -> Option<i64> {
        match (self, operands) {
            (Self::Add, [left, right]) => left.checked_add(*right),
            (Self::Subtract, [left, right]) => left.checked_sub(*right),
            (Self::Multiply, [left, right]) => left.checked_mul(*right),
            (Self::Divide, [left, right]) => left.checked_div(*right),
            (Self::Remainder, [left, right]) => left.checked_rem(*right),
            (Self::Abs, [value]) => value.checked_abs(),
            (Self::Min, [left, right]) => Some(*left.min(right)),
            (Self::Max, [left, right]) => Some(*left.max(right)),
            (Self::Negate, [value]) => value.checked_neg(),
            (Self::Clamp, [value, min, max]) if min <= max => Some((*value).clamp(*min, *max)),
            _ => None,
        }
    }
    pub fn compare(self, left: i64, right: i64, operator: &str) -> Option<bool> {
        if self != Self::Compare {
            return None;
        }
        Some(match operator {
            "eq" => left == right,
            "ne" => left != right,
            "lt" => left < right,
            "le" => left <= right,
            "gt" => left > right,
            "ge" => left >= right,
            _ => return None,
        })
    }
    pub fn boolean(self, left: bool, right: Option<bool>) -> Option<bool> {
        match (self, right) {
            (Self::And, Some(right)) => Some(left && right),
            (Self::Or, Some(right)) => Some(left || right),
            (Self::Not, None) => Some(!left),
            _ => None,
        }
    }

    /// Compatibility for callers that have only a canonical pair.
    pub fn literal_refusal(
        self,
        left: Option<&Input>,
        right: Option<&Input>,
    ) -> Option<ScalarLiteralRefusal> {
        self.literal_refusal_for(|key| match key {
            "left" => left,
            "right" => right,
            _ => None,
        })
    }

    /// Refuse what is knowable without resolving any declaration or value.
    /// A known zero divisor and reversed literal bounds are invalid even when
    /// another operand will be supplied at run time.
    pub fn literal_refusal_for<'a>(
        self,
        input: impl Fn(&str) -> Option<&'a Input>,
    ) -> Option<ScalarLiteralRefusal> {
        let integer = |key| match input(key) {
            Some(Input::Integer(value)) => Some(*value),
            _ => None,
        };
        match self {
            Self::Divide | Self::Remainder if integer("right") == Some(0) => {
                Some(ScalarLiteralRefusal::ZeroDivisor)
            }
            Self::Clamp => match (integer("min"), integer("max")) {
                (Some(min), Some(max)) if min > max => Some(ScalarLiteralRefusal::InvertedBounds),
                _ => None,
            },
            Self::Abs | Self::Negate => self
                .checked_integer_operands(&[integer("value")?])
                .is_none()
                .then_some(ScalarLiteralRefusal::ResultOverflow),
            Self::Add | Self::Subtract | Self::Multiply | Self::Divide | Self::Remainder => self
                .checked_integer_operands(&[integer("left")?, integer("right")?])
                .is_none()
                .then_some(ScalarLiteralRefusal::ResultOverflow),
            _ => None,
        }
    }

    pub fn validate_bindings(self, action: &Action, bindings: &Bindings) -> Result<(), EditError> {
        let invalid = EditError::InvalidBinding;
        let keys = self.input_keys();
        if action.effect != Effect::Pure
            || !action.capabilities.is_empty()
            || action.fields.len() != keys.len() + 1
            || bindings.inputs.len() != keys.len()
            || bindings.outputs.len() != 1
            || !bindings.outputs.contains_key("result")
        {
            return Err(invalid);
        }
        for key in keys {
            let (ty, choices) = if self.integer_input(key) {
                (FieldType::Integer, Choices::Unspecified)
            } else if self.boolean_input(key) {
                (FieldType::Boolean, Choices::Unspecified)
            } else if self == Self::Compare && *key == "operator" {
                (FieldType::Text, Choices::Known(NUMBER_COMPARE_OPERATORS))
            } else {
                return Err(invalid);
            };
            if !action.fields.iter().any(|field| {
                field.key == *key
                    && field.role == Role::Input
                    && field.ty == ty
                    && field.required
                    && field.choices == choices
            }) {
                return Err(invalid);
            }
            match (ty, bindings.inputs.get(*key)) {
                (FieldType::Integer, Some(Input::Integer(_) | Input::Variable(_)))
                | (FieldType::Boolean, Some(Input::Boolean(_) | Input::Variable(_))) => (),
                (FieldType::Text, Some(Input::Text(op)))
                    if NUMBER_COMPARE_OPERATORS.contains(&op.as_str()) => {}
                _ => return Err(invalid),
            }
        }
        let output = if self.output_integer() {
            FieldType::Integer
        } else {
            FieldType::Boolean
        };
        if !action.fields.iter().any(|f| {
            f.key == "result"
                && f.role == Role::Output
                && f.ty == output
                && f.required
                && f.choices == Choices::Unspecified
        }) {
            return Err(invalid);
        }
        if self
            .literal_refusal_for(|key| bindings.inputs.get(key))
            .is_some()
        {
            return Err(invalid);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_refusal_preserves_checked_integer_and_never_evaluates_references() {
        use ScalarLiteralRefusal::{ResultOverflow, ZeroDivisor};
        use ScalarOperation::{Add, And, Compare, Divide, Multiply, Subtract};
        let input = |value| Some(Input::Integer(value));
        let check = |operation: ScalarOperation, a, b| {
            operation.literal_refusal(input(a).as_ref(), input(b).as_ref())
        };
        for (op, a, b) in [
            (Add, i64::MAX, 1),
            (Subtract, i64::MIN, 1),
            (Multiply, i64::MAX, 2),
            (Divide, i64::MIN, -1),
        ] {
            assert_eq!(check(op, a, b), Some(ResultOverflow));
        }
        assert_eq!(check(Divide, i64::MIN, 0), Some(ZeroDivisor));
        assert_eq!(check(Divide, i64::MIN, 1), None);
        assert_eq!(check(Multiply, i64::MAX, 0), None);
        assert_eq!(check(Compare, i64::MIN, -1), None);
        assert_eq!(check(And, 0, 0), None);
        let reference = Input::Variable(crate::Id::new("operand").unwrap());
        assert_eq!(
            Divide.literal_refusal(Some(&reference), input(0).as_ref()),
            Some(ZeroDivisor)
        );
        assert_eq!(
            Divide.literal_refusal(input(i64::MIN).as_ref(), Some(&reference)),
            None
        );
        assert_eq!(Add.literal_refusal(Some(&reference), None), None);
    }

    #[test]
    fn v37_integer_operations_use_exact_i64_and_refuse_invalid_arity_or_domain() {
        use ScalarOperation::{Abs, Clamp, Max, Min, Negate, Remainder};
        for (op, inputs, result) in [
            (Remainder, &[-7, 3][..], Some(-1)),
            (Remainder, &[7, -3], Some(1)),
            (Remainder, &[i64::MIN, -1], None),
            (Remainder, &[7, 0], None),
            (Abs, &[-7], Some(7)),
            (Abs, &[i64::MIN], None),
            (Min, &[i64::MIN, i64::MAX], Some(i64::MIN)),
            (Max, &[i64::MIN, i64::MAX], Some(i64::MAX)),
            (Negate, &[i64::MAX], Some(-i64::MAX)),
            (Negate, &[i64::MIN], None),
            (Clamp, &[i64::MIN, -4, 9], Some(-4)),
            (Clamp, &[i64::MAX, -4, 9], Some(9)),
            (Clamp, &[2, -4, 9], Some(2)),
            (Clamp, &[2, 9, 9], Some(9)),
            (Clamp, &[2, 9, -4], None),
            (Clamp, &[2, 9], None),
            (Abs, &[2, 9], None),
            (Negate, &[], None),
        ] {
            assert_eq!(
                op.checked_integer_operands(inputs),
                result,
                "{op:?} {inputs:?}"
            );
        }
        let reference = Input::Variable(crate::Id::new("operand").unwrap());
        let zero = Input::Integer(0);
        let bounds = [
            ("value", reference.clone()),
            ("min", Input::Integer(2)),
            ("max", zero.clone()),
        ];
        assert_eq!(
            Clamp.literal_refusal_for(|key| bounds
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value)),
            Some(ScalarLiteralRefusal::InvertedBounds)
        );
        assert_eq!(
            Remainder.literal_refusal(Some(&reference), Some(&zero)),
            Some(ScalarLiteralRefusal::ZeroDivisor)
        );
        assert_eq!(
            Abs.literal_refusal_for(|key| (key == "value").then_some(&reference)),
            None
        );
    }

    #[test]
    fn v37_integer_catalog_round_trips_exact_directed_profiles_and_refuses_extra_or_crossed_fields()
    {
        for (id, keys) in [
            ("number.remainder", &["left", "right"][..]),
            ("number.abs", &["value"]),
            ("number.min", &["left", "right"]),
            ("number.max", &["left", "right"]),
            ("number.negate", &["value"]),
            ("number.clamp", &["value", "min", "max"]),
        ] {
            let op = ScalarOperation::from_identity(id, 1).unwrap();
            assert!(ScalarOperation::from_identity(id, 2).is_none());
            assert!(op.output_integer());
            assert_eq!(op.input_keys(), keys);
            assert!(!op.integer_input("result") && !op.boolean_input(keys[0]));
            let mut bindings = Bindings::default();
            for key in keys {
                assert!(op.integer_input(key));
                bindings.inputs.insert((*key).into(), Input::Integer(1));
            }
            bindings
                .outputs
                .insert("result".into(), crate::Id::new("n").unwrap());
            let action = crate::Action::catalog(id, 1, bindings.clone()).unwrap();
            assert_eq!((action.id(), action.version()), (id, 1));
            bindings
                .inputs
                .insert("not_a_field".into(), Input::Integer(1));
            assert!(crate::Action::catalog(id, 1, bindings.clone()).is_err());
            bindings.inputs.remove("not_a_field");
            bindings.inputs.insert(keys[0].into(), Input::Boolean(true));
            assert!(crate::Action::catalog(id, 1, bindings).is_err());
        }
    }
}
