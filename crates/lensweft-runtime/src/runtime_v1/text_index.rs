//! Bounded, exact V37 Text/index adapter; caller owns the pinned value store.
use super::{Failure, Value};
use lensweft_editor::{
    text_index::{Argument, Error, Operation, ResultValue},
    Action, Id, Input, Scalar,
};
use std::collections::HashMap;

pub(super) struct TextIndexV1<'a> {
    op: Operation,
    inputs: Vec<&'a Input>,
    destination: &'a Id,
}
impl<'a> TextIndexV1<'a> {
    pub(super) fn admit(action: &'a Action) -> Result<Self, Failure> {
        let op =
            Operation::resolve(action.id(), action.version()).ok_or(Failure::UnsupportedAction)?;
        let Action::Catalog(node) = action else {
            return Err(Failure::InvalidBinding);
        };
        let bindings = node.bindings();
        op.validate_bindings(action.id(), action.version(), bindings)
            .map_err(|_| Failure::InvalidBinding)?;
        let destination = bindings
            .outputs
            .get(op.output().0)
            .ok_or(Failure::InvalidBinding)?;
        let inputs = op
            .keys()
            .iter()
            .map(|key| bindings.inputs.get(*key).ok_or(Failure::InvalidBinding))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            op,
            inputs,
            destination,
        })
    }
    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }
    pub(super) fn output_type(&self) -> Scalar {
        self.op.output().1
    }
    pub(super) fn references(&self) -> impl Iterator<Item = (&'a Id, Scalar)> + '_ {
        self.op
            .keys()
            .iter()
            .zip(self.inputs.iter())
            .filter_map(|(key, input)| {
                if let Input::Variable(id) = input {
                    self.op.input_type(key).map(|ty| (id, ty))
                } else {
                    None
                }
            })
    }
    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
    ) -> Result<Value, Failure> {
        let args = self
            .inputs
            .iter()
            .map(|input| {
                Ok(match input {
                    Input::Text(t) => Argument::Text(t),
                    Input::Integer(n) => Argument::Integer(*n),
                    Input::Variable(id) => match values.get(id).or_else(|| host.get(id)) {
                        Some(Value::Text(t)) => Argument::Text(t),
                        Some(Value::Integer(n)) => Argument::Integer(*n),
                        _ => return Err(Failure::MissingValue),
                    },
                    _ => return Err(Failure::InvalidBinding),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        match self.op.evaluate(&args).map_err(|error| match error {
            Error::Limit => Failure::Limit,
            Error::Invalid => Failure::InvalidBinding,
        })? {
            ResultValue::Text(t) => Ok(Value::Text(t)),
            ResultValue::Integer(n) => Ok(Value::Integer(n)),
        }
    }
}
