//! Exact admitted var.set@2 leaf. The pinned coordinator owns definite
//! assignment, host admission, charging the result and atomic publication.
//! No generic Any, external effect, declaration creation, or V1 expansion.
use super::Value;
use crate::portable_text::{Error, MAX_TEXT_BYTES};
use lensweft_editor::{
    set_variable_scalar_fields, set_variable_scalar_type, Action, Id, Input, Scalar, Variable,
    SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION,
};
use std::collections::HashMap;

pub(super) struct SetScalarV2<'a> {
    input: &'a Input,
    destination: &'a Id,
    kind: Scalar,
}

impl<'a> SetScalarV2<'a> {
    pub(super) fn admit(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        if (action.id(), action.version()) != (SET_VARIABLE_ID, SET_VARIABLE_SCALAR_VERSION) {
            return Err(Error::Unsupported);
        }
        let Action::Catalog(node) = action else {
            return Err(Error::Unsupported);
        };
        let [input, output] = set_variable_scalar_fields().ok_or(Error::Unsupported)?;
        let bindings = node.bindings();
        let input = bindings
            .inputs
            .get(input.key)
            .ok_or(Error::InvalidBinding)?;
        let destination = bindings
            .outputs
            .get(output.key)
            .ok_or(Error::InvalidBinding)?;
        // The coordinator supplies a unique decoded declaration index. Recheck
        // the exact IDs inside the values; no aliasing by caption or map key.
        let exact = |id: &Id| {
            variables
                .get(id)
                .filter(|variable| &variable.id == id)
                .copied()
                .ok_or(Error::InvalidBinding)
        };
        let mut declarations = vec![exact(destination)?.clone()];
        if let Input::Variable(source) = input {
            if source == destination {
                return Err(Error::InvalidBinding);
            }
            declarations.push(exact(source)?.clone());
        }
        let kind =
            set_variable_scalar_type(bindings, &declarations).map_err(|_| Error::InvalidBinding)?;
        if matches!(input, Input::Text(text) if text.len() > MAX_TEXT_BYTES) {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            input,
            destination,
            kind,
        })
    }

    pub(super) fn source(&self) -> Option<&'a Id> {
        match self.input {
            Input::Variable(source) => Some(source),
            _ => None,
        }
    }

    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }

    pub(super) fn kind(&self) -> Scalar {
        self.kind
    }

    /// Compute a bounded pending value only. A produced reference requires the
    /// coordinator's exact earlier value; a literal must not receive a value.
    pub(super) fn evaluate(
        &self,
        source_value: Option<&Value>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Value, Error> {
        check()?;
        let pending = match (self.input, source_value, self.kind) {
            (Input::Text(text), None, Scalar::Text)
            | (Input::Variable(_), Some(Value::Text(text)), Scalar::Text) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(Error::TooLarge);
                }
                Value::Text(text.clone())
            }
            (Input::Boolean(value), None, Scalar::Boolean)
            | (Input::Variable(_), Some(Value::Boolean(value)), Scalar::Boolean) => {
                Value::Boolean(*value)
            }
            (Input::Integer(value), None, Scalar::Integer)
            | (Input::Variable(_), Some(Value::Integer(value)), Scalar::Integer) => {
                Value::Integer(*value)
            }
            _ => return Err(Error::InvalidBinding),
        };
        check()?;
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{Bindings, Scope};
    use lensweft_wait::WaitError;

    fn id(raw: &str) -> Id {
        Id::new(raw).unwrap()
    }
    fn var(raw: &str, ty: Scalar, scope: Scope) -> Variable {
        Variable {
            id: id(raw),
            name: "Same".into(),
            ty,
            scope,
        }
    }
    fn action(input: Input, destination: &str) -> Action {
        Action::catalog(
            SET_VARIABLE_ID,
            SET_VARIABLE_SCALAR_VERSION,
            Bindings {
                inputs: [("value".into(), input)].into(),
                outputs: [("value".into(), id(destination))].into(),
            },
        )
        .unwrap()
    }

    #[test]
    fn set_scalar_v2_exact_literal_and_reference_pending_values() {
        for (kind, input, source, expected) in [
            (
                Scalar::Text,
                Input::Text("  Việt  ".into()),
                Value::Text("  Việt  ".into()),
                Value::Text("  Việt  ".into()),
            ),
            (
                Scalar::Boolean,
                Input::Boolean(false),
                Value::Boolean(false),
                Value::Boolean(false),
            ),
            (
                Scalar::Integer,
                Input::Integer(i64::MIN),
                Value::Integer(i64::MIN),
                Value::Integer(i64::MIN),
            ),
        ] {
            let declarations = [
                var("source", kind, Scope::Local),
                var("destination", kind, Scope::Output),
            ];
            let index = declarations.iter().map(|v| (&v.id, v)).collect();
            let literal = action(input, "destination");
            let adapter = SetScalarV2::admit(&literal, &index).unwrap();
            assert!(adapter.source().is_none());
            assert_eq!(adapter.kind(), kind);
            assert_eq!(adapter.destination(), &id("destination"));
            let value = adapter.evaluate(None, || Ok(())).unwrap();
            assert_eq!(value.kind(), kind);
            let exact = |a: &Value, b: &Value| match (a, b) {
                (Value::Text(a), Value::Text(b)) => a == b,
                (Value::Boolean(a), Value::Boolean(b)) => a == b,
                (Value::Integer(a), Value::Integer(b)) => a == b,
                _ => false,
            };
            assert!(exact(&value, &expected));
            assert!(matches!(
                adapter.evaluate(Some(&source), || Ok(())),
                Err(Error::InvalidBinding)
            ));
            let reference = action(Input::Variable(id("source")), "destination");
            let adapter = SetScalarV2::admit(&reference, &index).unwrap();
            assert_eq!(adapter.source(), Some(&id("source")));
            assert!(exact(
                &adapter.evaluate(Some(&source), || Ok(())).unwrap(),
                &expected
            ));
            assert!(matches!(
                adapter.evaluate(None, || Ok(())),
                Err(Error::InvalidBinding)
            ));
        }
    }

    #[test]
    fn set_scalar_v2_rejects_wrong_type_alias_limit_and_cancel() {
        let declarations = [
            var("source", Scalar::Text, Scope::Input),
            var("destination", Scalar::Text, Scope::Output),
            var("flag", Scalar::Boolean, Scope::Output),
        ];
        let index = declarations.iter().map(|v| (&v.id, v)).collect();
        let reference = action(Input::Variable(id("source")), "destination");
        let adapter = SetScalarV2::admit(&reference, &index).unwrap();
        assert!(matches!(
            adapter.evaluate(Some(&Value::Boolean(true)), || Ok(())),
            Err(Error::InvalidBinding)
        ));
        assert!(matches!(
            adapter.evaluate(
                Some(&Value::Text("x".repeat(MAX_TEXT_BYTES + 1))),
                || Ok(())
            ),
            Err(Error::TooLarge)
        ));
        let mismatched = action(Input::Variable(id("source")), "flag");
        assert!(matches!(
            SetScalarV2::admit(&mismatched, &index),
            Err(Error::InvalidBinding)
        ));
        let forged = HashMap::from([
            (&declarations[0].id, &declarations[1]),
            (&declarations[1].id, &declarations[1]),
        ]);
        assert!(matches!(
            SetScalarV2::admit(&reference, &forged),
            Err(Error::InvalidBinding)
        ));
        let source = Value::Text("preserve".into());
        let mut polls = 0;
        assert!(matches!(
            adapter.evaluate(Some(&source), || {
                polls += 1;
                if polls == 2 {
                    Err(Error::Wait(WaitError::Cancelled))
                } else {
                    Ok(())
                }
            }),
            Err(Error::Wait(WaitError::Cancelled))
        ));
        assert_eq!(polls, 2);
    }
}
