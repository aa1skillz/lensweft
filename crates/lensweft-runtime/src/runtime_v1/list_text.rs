//! V37 List<Text> operations over the coordinator's actual prior typed values.
//! The List source is never fetched from host inputs or from literal metadata.
use super::{Failure, Value};
use crate::portable_text::Error;
use lensweft_catalog::{resolve, Kind};
use lensweft_editor::{
    list_text::{ListTextOperation, MAX_LIST_TEXT_BYTES, MAX_LIST_TEXT_PARTS},
    Action, Id, Input, Scalar,
};
use std::collections::HashMap;

pub(super) struct ListTextV1<'a> {
    operation: ListTextOperation,
    parts: &'a Id,
    destination: &'a Id,
    args: Vec<(&'static str, &'a Input)>,
}

impl<'a> ListTextV1<'a> {
    pub(super) fn admit(action: &'a Action) -> Result<Self, Failure> {
        let operation = ListTextOperation::from_identity(action.id(), action.version())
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
        let Some(Input::Variable(parts)) = bindings.inputs.get("parts") else {
            return Err(Failure::InvalidBinding);
        };
        let destination = bindings
            .outputs
            .get(operation.output().0)
            .ok_or(Failure::InvalidBinding)?;
        let args = operation
            .input_keys()
            .iter()
            .skip(1)
            .map(|&key| {
                Ok((
                    key,
                    bindings.inputs.get(key).ok_or(Failure::InvalidBinding)?,
                ))
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        Ok(Self {
            operation,
            parts,
            destination,
            args,
        })
    }
    pub(super) fn parts_id(&self) -> &'a Id {
        self.parts
    }
    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }
    pub(super) fn output_type(&self) -> Scalar {
        self.operation.output().1
    }
    pub(super) fn scalar_refs(&self) -> impl Iterator<Item = (&'a Id, Scalar)> + '_ {
        self.args
            .iter()
            .filter_map(move |(key, input)| match input {
                Input::Variable(id) => {
                    Some((id, self.operation.input_type(key).expect("exact args")))
                }
                _ => None,
            })
    }
    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<(Value, usize), Failure> {
        check()?;
        let Some(Value::ListText(parts)) = values.get(self.parts) else {
            return Err(Failure::MissingValue);
        };
        validate_list(parts, &mut check)?;
        let integer = |key: &str| -> Result<usize, Failure> {
            let input = self
                .args
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, input)| *input)
                .ok_or(Failure::InvalidBinding)?;
            let value = match input {
                Input::Integer(value) => *value,
                Input::Variable(id) => match values.get(id).or_else(|| host.get(id)) {
                    Some(Value::Integer(value)) => *value,
                    _ => return Err(Failure::MissingValue),
                },
                _ => return Err(Failure::InvalidBinding),
            };
            usize::try_from(value).map_err(|_| Failure::InvalidBinding)
        };
        let text = |key: &str| -> Result<&str, Failure> {
            let input = self
                .args
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, input)| *input)
                .ok_or(Failure::InvalidBinding)?;
            let value = match input {
                Input::Text(value) => value.as_str(),
                Input::Variable(id) => match values.get(id).or_else(|| host.get(id)) {
                    Some(Value::Text(value)) => value.as_str(),
                    _ => return Err(Failure::MissingValue),
                },
                _ => return Err(Failure::InvalidBinding),
            };
            if value.len() > MAX_LIST_TEXT_BYTES {
                return Err(Failure::Limit);
            }
            Ok(value)
        };
        let result = match self.operation {
            ListTextOperation::Length => (Value::Integer(parts.len() as i64), 8),
            ListTextOperation::Get => {
                let value = parts
                    .get(integer("index")?)
                    .ok_or(Failure::InvalidBinding)?
                    .clone();
                let bytes = value.len();
                (Value::Text(value), bytes)
            }
            ListTextOperation::Contains => {
                let needle = text("text")?;
                let mut found = false;
                for part in parts {
                    check()?;
                    if part == needle {
                        found = true;
                        break;
                    }
                }
                (Value::Boolean(found), 1)
            }
            ListTextOperation::Slice => {
                let start = integer("start")?;
                let count = integer("count")?;
                let end = start.checked_add(count).ok_or(Failure::InvalidBinding)?;
                let selected = parts.get(start..end).ok_or(Failure::InvalidBinding)?;
                copy_parts(selected.iter(), &mut check)?
            }
            ListTextOperation::Reverse => copy_parts(parts.iter().rev(), &mut check)?,
        };
        check()?;
        Ok(result)
    }
}

fn validate_list(
    parts: &[String],
    check: &mut impl FnMut() -> Result<(), Error>,
) -> Result<(), Failure> {
    if parts.len() > MAX_LIST_TEXT_PARTS {
        return Err(Failure::Limit);
    }
    let mut bytes = 0usize;
    for part in parts {
        check()?;
        bytes = bytes.checked_add(part.len()).ok_or(Failure::Limit)?;
        if bytes > MAX_LIST_TEXT_BYTES {
            return Err(Failure::Limit);
        }
    }
    Ok(())
}

fn copy_parts<'a>(
    parts: impl Iterator<Item = &'a String>,
    check: &mut impl FnMut() -> Result<(), Error>,
) -> Result<(Value, usize), Failure> {
    let mut output = Vec::new();
    let mut bytes = 0usize;
    for part in parts {
        check()?;
        bytes = bytes.checked_add(part.len()).ok_or(Failure::Limit)?;
        if bytes > MAX_LIST_TEXT_BYTES || output.len() >= MAX_LIST_TEXT_PARTS {
            return Err(Failure::Limit);
        }
        output.push(part.clone());
    }
    // The existing structured-run budget charges one unit even for empty parts.
    let bytes = bytes.checked_add(output.len()).ok_or(Failure::Limit)?;
    Ok((Value::ListText(output), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_wait::WaitError;

    #[test]
    fn list_kernel_bounds_aggregate_and_count_and_refuses_cooperative_stop() {
        assert_eq!(
            validate_list(&vec![String::new(); MAX_LIST_TEXT_PARTS], &mut || Ok(())),
            Ok(())
        );
        assert_eq!(
            validate_list(
                &vec![String::new(); MAX_LIST_TEXT_PARTS + 1],
                &mut || Ok(())
            ),
            Err(Failure::Limit)
        );
        assert_eq!(
            validate_list(&["x".repeat(MAX_LIST_TEXT_BYTES), "x".into()], &mut || Ok(
                ()
            )),
            Err(Failure::Limit)
        );
        let parts = ["".into(), "Đ".into(), "".into()];
        let mut checks = 0;
        let stopped = copy_parts(parts.iter(), &mut || {
            checks += 1;
            if checks == 2 {
                Err(Error::Wait(WaitError::Stopped))
            } else {
                Ok(())
            }
        });
        assert!(matches!(stopped, Err(Failure::Wait(WaitError::Stopped))));
        let (value, bytes) = copy_parts(parts.iter().rev(), &mut || Ok(())).unwrap();
        assert!(matches!(value,Value::ListText(parts) if parts==["","Đ",""]));
        assert_eq!(bytes, 5);
    }
}
