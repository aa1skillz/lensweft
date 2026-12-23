//! Pure text.join@1 adapter; only a coordinator-owned earlier List<Text>
//! output is eligible, never a generic collection or host-supplied list.
use crate::portable_text::{Error, MAX_SPLIT_PARTS, MAX_TEXT_BYTES};
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role, TEXT_JOIN_ID};
use lensweft_editor::{Action, Id, Input};

#[derive(Clone, Copy)]
enum Delimiter<'a> {
    Literal(&'a str),
    Reference(&'a Id),
}

pub(super) struct JoinTextV1<'a> {
    parts: &'a Id,
    delimiter: Delimiter<'a>,
    destination: &'a Id,
}

impl<'a> JoinTextV1<'a> {
    pub(super) fn admit(action: &'a Action) -> Result<Self, Error> {
        if (action.id(), action.version()) != (TEXT_JOIN_ID, 1) {
            return Err(Error::Unsupported);
        }
        let entry = resolve(TEXT_JOIN_ID, Some(1)).map_err(|_| Error::Unsupported)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(Error::Unsupported);
        };
        let expected = [
            (Role::VariableInput, "parts", FieldType::List),
            (Role::Input, "delimiter", FieldType::Text),
            (Role::Output, "text", FieldType::Text),
        ];
        if descriptor.effect != Effect::Pure
            || !descriptor.capabilities.is_empty()
            || descriptor.fields.len() != expected.len()
            || !expected.iter().all(|(role, key, ty)| {
                descriptor.fields.iter().any(|field| {
                    field.role == *role
                        && field.key == *key
                        && field.ty == *ty
                        && field.required
                        && field.choices == Choices::Unspecified
                })
            })
        {
            return Err(Error::Unsupported);
        }
        let Action::Catalog(node) = action else {
            return Err(Error::InvalidBinding);
        };
        let bindings = node.bindings();
        if bindings.inputs.len() != 2 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let destination = bindings.outputs.get("text").ok_or(Error::InvalidBinding)?;
        let Some(Input::Variable(parts)) = bindings.inputs.get("parts") else {
            return Err(Error::InvalidBinding);
        };
        if parts == destination {
            return Err(Error::InvalidBinding);
        }
        let delimiter = match bindings.inputs.get("delimiter") {
            Some(Input::Text(text)) if text.len() <= MAX_TEXT_BYTES => Delimiter::Literal(text),
            Some(Input::Text(_)) => return Err(Error::TooLarge),
            Some(Input::Variable(source)) if source != destination => Delimiter::Reference(source),
            _ => return Err(Error::InvalidBinding),
        };
        Ok(Self {
            parts,
            delimiter,
            destination,
        })
    }

    pub(super) fn parts_id(&self) -> &'a Id {
        self.parts
    }
    pub(super) fn delimiter_id(&self) -> Option<&'a Id> {
        match self.delimiter {
            Delimiter::Literal(_) => None,
            Delimiter::Reference(source) => Some(source),
        }
    }
    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }

    /// The coordinator must provide the exact prior typed ListText value and,
    /// only for reference mode, a resolved Text delimiter. No partial output.
    pub(super) fn execute(
        &self,
        parts: &[String],
        delimiter: Option<&str>,
        check: impl FnMut() -> Result<(), Error>,
    ) -> Result<String, Error> {
        let delimiter = match (self.delimiter, delimiter) {
            (Delimiter::Literal(text), None) => text,
            (Delimiter::Reference(_), Some(text)) => text,
            _ => return Err(Error::InvalidBinding),
        };
        join(parts, delimiter, check)
    }
}

fn join(
    parts: &[String],
    delimiter: &str,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<String, Error> {
    check()?;
    if parts.len() > MAX_SPLIT_PARTS || delimiter.len() > MAX_TEXT_BYTES {
        return Err(Error::TooLarge);
    }
    let mut output = String::new();
    for (index, part) in parts.iter().enumerate() {
        check()?;
        let separator = if index == 0 { "" } else { delimiter };
        let length = output
            .len()
            .checked_add(separator.len())
            .and_then(|n| n.checked_add(part.len()))
            .ok_or(Error::TooLarge)?;
        if length > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        output.push_str(separator);
        output.push_str(part);
    }
    check()?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_wait::WaitError;
    #[test]
    fn joins_order_empty_parts_exact_bytes_and_refuses_limits() {
        let parts = ["", "Đơn", "", "2026", ""].map(str::to_owned);
        assert_eq!(join(&parts, "::", || Ok(())).unwrap(), "::Đơn::::2026::");
        assert_eq!(join(&parts, "", || Ok(())).unwrap(), "Đơn2026");
        assert_eq!(join(&[], "::", || Ok(())).unwrap(), "");
        assert!(matches!(
            join(&vec!["".into(); MAX_SPLIT_PARTS + 1], "", || Ok(())),
            Err(Error::TooLarge)
        ));
        assert_eq!(
            join(&["x".repeat(MAX_TEXT_BYTES)], "", || Ok(()))
                .unwrap()
                .len(),
            MAX_TEXT_BYTES
        );
        assert!(matches!(
            join(&["x".repeat(MAX_TEXT_BYTES), "".into()], ":", || Ok(())),
            Err(Error::TooLarge)
        ));
        let mut checks = 0;
        assert!(matches!(
            join(&parts, "::", || {
                checks += 1;
                if checks == 3 {
                    Err(Error::Wait(WaitError::Cancelled))
                } else {
                    Ok(())
                }
            }),
            Err(Error::Wait(WaitError::Cancelled))
        ));
    }
}
