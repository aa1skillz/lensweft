//! Exact V37 clock-free Date operations with checked atomic output batching.
use super::{Failure, Value};
use lensweft_catalog::{resolve, Kind};
use lensweft_editor::{
    date_ops::{DateOperation, DateResult},
    Action, Date, Id, Input, Scalar,
};
use std::collections::HashMap;

enum DateOperand<'a> {
    Literal(Date),
    Reference(&'a Id),
}

pub(super) struct DateDerivedV1<'a> {
    operation: DateOperation,
    dates: Vec<DateOperand<'a>>,
    operator: Option<&'a str>,
    outputs: Vec<(&'a Id, Scalar)>,
}

impl<'a> DateDerivedV1<'a> {
    pub(super) fn admit(action: &'a Action) -> Result<Self, Failure> {
        let operation = DateOperation::from_identity(action.id(), action.version())
            .ok_or(Failure::UnsupportedAction)?;
        let entry =
            resolve(action.id(), Some(action.version())).map_err(|_| Failure::UnsupportedAction)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(Failure::UnsupportedAction);
        };
        let Action::Catalog(node) = action else {
            return Err(Failure::InvalidBinding);
        };
        let bindings = node.bindings();
        operation
            .validate_bindings(descriptor, bindings)
            .map_err(|_| Failure::InvalidBinding)?;
        let mut dates = Vec::new();
        let mut operator = None;
        for key in operation.input_keys() {
            let input = bindings.inputs.get(*key).ok_or(Failure::InvalidBinding)?;
            match input {
                Input::Date(value) if operation.is_date_input(key) => {
                    dates.push(DateOperand::Literal(*value))
                }
                Input::Variable(id) if operation.is_date_input(key) => {
                    dates.push(DateOperand::Reference(id))
                }
                Input::Text(value) if *key == "operator" => operator = Some(value.as_str()),
                _ => return Err(Failure::InvalidBinding),
            }
        }
        let outputs = operation
            .output_fields()
            .iter()
            .map(|(key, ty)| {
                Ok((
                    bindings.outputs.get(*key).ok_or(Failure::InvalidBinding)?,
                    *ty,
                ))
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        Ok(Self {
            operation,
            dates,
            operator,
            outputs,
        })
    }
    pub(super) fn references(&self) -> impl Iterator<Item = &'a Id> + '_ {
        self.dates.iter().filter_map(|operand| match operand {
            DateOperand::Literal(_) => None,
            DateOperand::Reference(id) => Some(*id),
        })
    }
    pub(super) fn outputs(&self) -> &[(&'a Id, Scalar)] {
        &self.outputs
    }
    /// Evaluate all fields first; callers charge and publish one complete batch.
    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
    ) -> Result<(Vec<Value>, usize), Failure> {
        let dates = self
            .dates
            .iter()
            .map(|operand| match operand {
                DateOperand::Literal(date) => Ok(*date),
                DateOperand::Reference(id) => match values.get(*id).or_else(|| host.get(*id)) {
                    Some(Value::Date(date)) => Ok(*date),
                    _ => Err(Failure::MissingValue),
                },
            })
            .collect::<Result<Vec<_>, _>>()?;
        let output = match self
            .operation
            .evaluate(&dates, self.operator)
            .ok_or(Failure::InvalidBinding)?
        {
            DateResult::Integer(value) => vec![Value::Integer(value)],
            DateResult::Boolean(value) => vec![Value::Boolean(value)],
            DateResult::Components(values) => values.into_iter().map(Value::Integer).collect(),
        };
        if output.len() != self.outputs.len() {
            return Err(Failure::InvalidBinding);
        }
        let mut bytes = 0usize;
        for (value, (_, kind)) in output.iter().zip(&self.outputs) {
            let cost = match (value, kind) {
                (Value::Integer(_), Scalar::Integer) => 8,
                (Value::Boolean(_), Scalar::Boolean) => 1,
                _ => return Err(Failure::InvalidBinding),
            };
            bytes = bytes.checked_add(cost).ok_or(Failure::Limit)?;
        }
        Ok((output, bytes))
    }
}
