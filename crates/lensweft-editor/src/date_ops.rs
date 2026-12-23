//! Exact approved V37 civil-Date profiles. No clock, locale, or DateTime mode.
use crate::{Bindings, Date, EditError, Input, Scalar};
use lensweft_catalog::{Action, Choices, Effect, FieldType, Role, NUMBER_COMPARE_OPERATORS};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DateOperation {
    Difference,
    Compare,
    Weekday,
    Components,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DateResult {
    Integer(i64),
    Boolean(bool),
    /// Ordered year, month, day. The coordinator publishes this as one batch.
    Components([i64; 3]),
}

impl DateOperation {
    pub fn from_identity(id: &str, version: u32) -> Option<Self> {
        if version != 1 {
            return None;
        }
        Some(match id {
            "date.difference" => Self::Difference,
            "date.compare" => Self::Compare,
            "date.weekday" => Self::Weekday,
            "date.components" => Self::Components,
            _ => return None,
        })
    }

    pub fn input_keys(self) -> &'static [&'static str] {
        match self {
            Self::Difference => &["left", "right"],
            Self::Compare => &["left", "right", "operator"],
            Self::Weekday | Self::Components => &["value"],
        }
    }

    pub fn is_date_input(self, key: &str) -> bool {
        key != "operator" && self.input_keys().contains(&key)
    }

    pub fn output_fields(self) -> &'static [(&'static str, Scalar)] {
        match self {
            Self::Difference => &[("days", Scalar::Integer)],
            Self::Compare => &[("result", Scalar::Boolean)],
            Self::Weekday => &[("day", Scalar::Integer)],
            Self::Components => &[
                ("year", Scalar::Integer),
                ("month", Scalar::Integer),
                ("day", Scalar::Integer),
            ],
        }
    }

    pub fn validate_bindings(
        self,
        descriptor: &Action,
        bindings: &Bindings,
    ) -> Result<(), EditError> {
        let invalid = EditError::InvalidBinding;
        let inputs = self.input_keys();
        let outputs = self.output_fields();
        if descriptor.version != 1
            || descriptor.effect != Effect::Pure
            || !descriptor.capabilities.is_empty()
            || descriptor.fields.len() != inputs.len() + outputs.len()
            || bindings.inputs.len() != inputs.len()
            || bindings.outputs.len() != outputs.len()
        {
            return Err(invalid);
        }
        let (input_fields, output_fields) = descriptor.fields.split_at(inputs.len());
        for (field, key) in input_fields.iter().zip(inputs) {
            if field.key != *key || field.role != Role::Input || !field.required {
                return Err(invalid);
            }
            let input = bindings.inputs.get(*key).ok_or(EditError::InvalidBinding)?;
            if self.is_date_input(key) {
                if field.ty != FieldType::Date
                    || field.choices != Choices::Unspecified
                    || !matches!(input, Input::Date(_) | Input::Variable(_))
                    || matches!(input, Input::Variable(source)
                        if bindings.outputs.values().any(|destination| destination == source))
                {
                    return Err(invalid);
                }
            } else if self != Self::Compare
                || field.ty != FieldType::Text
                || field.choices != Choices::Known(NUMBER_COMPARE_OPERATORS)
                || !matches!(input, Input::Text(op) if NUMBER_COMPARE_OPERATORS.contains(&op.as_str()))
            {
                return Err(invalid);
            }
        }
        for (field, (key, ty)) in output_fields.iter().zip(outputs) {
            let expected = if *ty == Scalar::Boolean {
                FieldType::Boolean
            } else {
                FieldType::Integer
            };
            let destination = bindings
                .outputs
                .get(*key)
                .ok_or(EditError::InvalidBinding)?;
            if field.key != *key
                || field.role != Role::Output
                || field.ty != expected
                || field.choices != Choices::Unspecified
                || !field.required
                || bindings
                    .outputs
                    .values()
                    .filter(|id| *id == destination)
                    .count()
                    != 1
            {
                return Err(invalid);
            }
        }
        Ok(())
    }

    /// Accept only the descriptor's exact typed operands, already resolved
    /// by the bounded coordinator from literal or proven stable input IDs.
    pub fn evaluate(self, dates: &[Date], operator: Option<&str>) -> Option<DateResult> {
        Some(match (self, dates, operator) {
            (Self::Difference, [left, right], None) => {
                DateResult::Integer(left.checked_days_since(*right)?)
            }
            (Self::Compare, [left, right], Some(op)) => {
                let order = left.components().cmp(&right.components());
                DateResult::Boolean(match op {
                    "eq" => order.is_eq(),
                    "ne" => order.is_ne(),
                    "lt" => order.is_lt(),
                    "le" => order.is_le(),
                    "gt" => order.is_gt(),
                    "ge" => order.is_ge(),
                    _ => return None,
                })
            }
            (Self::Weekday, [value], None) => DateResult::Integer(value.iso_weekday()),
            (Self::Components, [value], None) => {
                let (year, month, day) = value.components();
                DateResult::Components([i64::from(year), i64::from(month), i64::from(day)])
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Id;
    use lensweft_catalog::{resolve, Kind};

    fn civil(s: &str) -> Date {
        Date::from_wire(s).unwrap()
    }

    #[test]
    fn calendar_adapters_are_signed_ordered_and_clock_free() {
        use DateOperation::{Compare, Components, Difference, Weekday};
        use DateResult::{Boolean, Integer};
        let earliest = civil("0001-01-01");
        let latest = civil("9999-12-31");
        let leap = civil("2000-02-29");
        let march = civil("2000-03-01");
        assert_eq!(
            Difference.evaluate(&[earliest, earliest], None),
            Some(Integer(0))
        );
        assert_eq!(
            Difference.evaluate(&[latest, earliest], None),
            Some(Integer(3_652_058))
        );
        assert_eq!(
            Difference.evaluate(&[earliest, latest], None),
            Some(Integer(-3_652_058))
        );
        assert_eq!(Difference.evaluate(&[march, leap], None), Some(Integer(1)));
        assert_eq!(leap.checked_add_days(1), Some(march));
        assert_eq!(
            civil("1900-03-01").checked_days_since(civil("1900-02-28")),
            Some(1)
        );
        assert_eq!(
            civil("2000-03-01").checked_days_since(civil("2000-02-28")),
            Some(2)
        );
        assert_eq!(Weekday.evaluate(&[earliest], None), Some(Integer(1)));
        assert_eq!(
            Weekday.evaluate(&[civil("1970-01-01")], None),
            Some(Integer(4))
        );
        assert_eq!(
            Weekday.evaluate(&[civil("2024-12-22")], None),
            Some(Integer(7))
        );
        assert_eq!(
            Components.evaluate(&[leap], None),
            Some(DateResult::Components([2000, 2, 29]))
        );
        for (token, expected) in [
            ("eq", false),
            ("ne", true),
            ("lt", true),
            ("le", true),
            ("gt", false),
            ("ge", false),
        ] {
            assert_eq!(
                Compare.evaluate(&[leap, march], Some(token)),
                Some(Boolean(expected))
            );
        }
        assert_eq!(
            Compare.evaluate(&[leap, leap], Some("eq")),
            Some(Boolean(true))
        );
        assert_eq!(Compare.evaluate(&[leap, march], Some("LT")), None);
        assert_eq!(Compare.evaluate(&[leap, march], None), None);
        assert_eq!(Difference.evaluate(&[leap], None), None);
        assert_eq!(Components.evaluate(&[leap], Some("eq")), None);
    }

    #[test]
    fn date_profiles_reject_extra_wrong_typed_and_aliased_bindings_before_mutation() {
        for id in [
            "date.difference",
            "date.compare",
            "date.weekday",
            "date.components",
        ] {
            let op = DateOperation::from_identity(id, 1).unwrap();
            assert!(DateOperation::from_identity(id, 2).is_none());
            let Kind::Action(descriptor) = &resolve(id, Some(1)).unwrap().kind else {
                panic!("approved Action")
            };
            let mut bindings = Bindings::default();
            for key in op.input_keys() {
                let input = if op.is_date_input(key) {
                    Input::Date(civil("2024-02-29"))
                } else {
                    Input::Text("eq".into())
                };
                bindings.inputs.insert((*key).into(), input);
            }
            for (key, _) in op.output_fields() {
                bindings
                    .outputs
                    .insert((*key).into(), Id::new(key).unwrap());
            }
            assert!(op.validate_bindings(descriptor, &bindings).is_ok());
            let first = op.input_keys()[0];
            let original = bindings
                .inputs
                .insert(first.into(), Input::Text("2024-02-29".into()))
                .unwrap();
            assert_eq!(
                op.validate_bindings(descriptor, &bindings),
                Err(EditError::InvalidBinding)
            );
            bindings.inputs.insert(first.into(), original);
            bindings
                .inputs
                .insert("extra".into(), Input::Date(civil("2024-02-29")));
            assert_eq!(
                op.validate_bindings(descriptor, &bindings),
                Err(EditError::InvalidBinding)
            );
            bindings.inputs.remove("extra");
            let output = op.output_fields()[0].0;
            bindings.inputs.insert(
                first.into(),
                Input::Variable(bindings.outputs[output].clone()),
            );
            assert_eq!(
                op.validate_bindings(descriptor, &bindings),
                Err(EditError::InvalidBinding)
            );
            bindings.inputs.insert(
                first.into(),
                Input::Variable(Id::new("stable_date").unwrap()),
            );
            assert!(op.validate_bindings(descriptor, &bindings).is_ok());
            if op == DateOperation::Components {
                bindings
                    .outputs
                    .insert("day".into(), bindings.outputs["month"].clone());
                assert_eq!(
                    op.validate_bindings(descriptor, &bindings),
                    Err(EditError::InvalidBinding)
                );
            }
            if op == DateOperation::Compare {
                bindings.inputs.insert(
                    "operator".into(),
                    Input::Variable(Id::new("token").unwrap()),
                );
                assert_eq!(
                    op.validate_bindings(descriptor, &bindings),
                    Err(EditError::InvalidBinding)
                );
            }
        }
    }
}
