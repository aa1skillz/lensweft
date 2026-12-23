//! Exact V37 bounded List<Text> authoring. Generic List declarations are not
//! proof of values; the existing prior producer traversal establishes lineage.
use crate::{Bindings, EditError, Input, Scalar};
use lensweft_catalog::{resolve, Action, Choices, Effect, Field, FieldType, Kind, Role};

pub const MAX_LIST_TEXT_PARTS: usize = 256;
pub const MAX_LIST_TEXT_BYTES: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListTextOperation {
    Length,
    Get,
    Contains,
    Slice,
    Reverse,
}

impl ListTextOperation {
    pub fn from_identity(id: &str, version: u32) -> Option<Self> {
        if version != 1 {
            return None;
        }
        Some(match id {
            "list.length" => Self::Length,
            "list.get" => Self::Get,
            "list.contains" => Self::Contains,
            "list.slice" => Self::Slice,
            "list.reverse" => Self::Reverse,
            _ => return None,
        })
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Length => "list.length",
            Self::Get => "list.get",
            Self::Contains => "list.contains",
            Self::Slice => "list.slice",
            Self::Reverse => "list.reverse",
        }
    }
    pub fn input_keys(self) -> &'static [&'static str] {
        match self {
            Self::Length | Self::Reverse => &["parts"],
            Self::Get => &["parts", "index"],
            Self::Contains => &["parts", "text"],
            Self::Slice => &["parts", "start", "count"],
        }
    }
    pub fn input_type(self, key: &str) -> Option<Scalar> {
        match (self, key) {
            (_, "parts") => Some(Scalar::List),
            (Self::Get, "index") | (Self::Slice, "start" | "count") => Some(Scalar::Integer),
            (Self::Contains, "text") => Some(Scalar::Text),
            _ => None,
        }
    }
    pub fn output(self) -> (&'static str, Scalar) {
        match self {
            Self::Length => ("length", Scalar::Integer),
            Self::Get => ("text", Scalar::Text),
            Self::Contains => ("result", Scalar::Boolean),
            Self::Slice | Self::Reverse => ("parts", Scalar::List),
        }
    }
    fn field_type(ty: Scalar) -> FieldType {
        match ty {
            Scalar::List => FieldType::List,
            Scalar::Integer => FieldType::Integer,
            Scalar::Text => FieldType::Text,
            Scalar::Boolean => FieldType::Boolean,
            _ => unreachable!("closed list profile"),
        }
    }
    pub fn fields(self) -> Option<&'static [Field]> {
        let entry = resolve(self.id(), Some(1)).ok()?;
        let Kind::Action(action) = &entry.kind else {
            return None;
        };
        (entry.id == self.id() && self.exact_descriptor(action)).then_some(action.fields)
    }
    pub fn exact_descriptor(self, action: &Action) -> bool {
        let (output, ty) = self.output();
        let keys = self.input_keys();
        let expected = keys
            .iter()
            .map(|&key| {
                (
                    key,
                    if key == "parts" {
                        Role::VariableInput
                    } else {
                        Role::Input
                    },
                    Self::field_type(self.input_type(key).expect("known key")),
                )
            })
            .chain([(output, Role::Output, Self::field_type(ty))]);
        action.version == 1
            && action.effect == Effect::Pure
            && action.capabilities.is_empty()
            && action.fields.len() == keys.len() + 1
            && action
                .fields
                .iter()
                .zip(expected)
                .all(|(field, (key, role, ty))| {
                    field.key == key
                        && field.role == role
                        && field.ty == ty
                        && field.required
                        && field.choices == Choices::Unspecified
                })
    }
    pub fn validate_bindings(self, action: &Action, bindings: &Bindings) -> Result<(), EditError> {
        let invalid = EditError::InvalidBinding;
        if !self.exact_descriptor(action)
            || bindings.inputs.len() != self.input_keys().len()
            || bindings.outputs.len() != 1
        {
            return Err(invalid);
        }
        let destination = bindings
            .outputs
            .get(self.output().0)
            .ok_or(EditError::InvalidBinding)?;
        let Some(Input::Variable(parts)) = bindings.inputs.get("parts") else {
            return Err(invalid);
        };
        if parts == destination {
            return Err(invalid);
        }
        for &key in self.input_keys().iter().skip(1) {
            match (self.input_type(key), bindings.inputs.get(key)) {
                (_, Some(Input::Variable(id))) if id != destination => (),
                (Some(Scalar::Integer), Some(Input::Integer(value)))
                    if *value >= 0
                        && *value <= MAX_LIST_TEXT_PARTS as i64
                        && (self != Self::Get || *value < MAX_LIST_TEXT_PARTS as i64) => {}
                (Some(Scalar::Text), Some(Input::Text(value)))
                    if value.len() <= MAX_LIST_TEXT_BYTES => {}
                _ => return Err(invalid),
            }
        }
        if self == Self::Slice {
            if let (Some(Input::Integer(start)), Some(Input::Integer(count))) =
                (bindings.inputs.get("start"), bindings.inputs.get("count"))
            {
                if start
                    .checked_add(*count)
                    .is_none_or(|end| end > MAX_LIST_TEXT_PARTS as i64)
                {
                    return Err(invalid);
                }
            }
        }
        Ok(())
    }
}
