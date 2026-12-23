//! Owner-approved V37, exact UTF-8 Text and Unicode-scalar indexing.
//! Shared between literal authoring validation and the bounded callable adapter.
use crate::{Bindings, EditError, Input, Scalar};
use lensweft_catalog::{Choices, FieldType, Role};
pub const MAX_BYTES: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Substring,
    IndexOf,
    Repeat,
    Pad,
    Count,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Limit,
}
#[derive(Clone, Copy, Debug)]
pub enum Argument<'a> {
    Text(&'a str),
    Integer(i64),
}
#[derive(Debug, PartialEq, Eq)]
pub enum ResultValue {
    Text(String),
    Integer(i64),
}
impl Operation {
    pub fn resolve(id: &str, version: u32) -> Option<Self> {
        if version != 1 {
            return None;
        }
        Some(match id {
            "text.substring" => Self::Substring,
            "text.index_of" => Self::IndexOf,
            "text.repeat" => Self::Repeat,
            "text.pad" => Self::Pad,
            "text.count" => Self::Count,
            _ => return None,
        })
    }
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Substring => &["text", "start", "count"],
            Self::IndexOf | Self::Count => &["text", "needle"],
            Self::Repeat => &["text", "count"],
            Self::Pad => &["text", "width", "pad", "side"],
        }
    }
    pub fn input_type(self, key: &str) -> Option<Scalar> {
        if !self.keys().contains(&key) || key == "side" {
            return None;
        }
        Some(if matches!(key, "start" | "count" | "width") {
            Scalar::Integer
        } else {
            Scalar::Text
        })
    }
    pub fn output(self) -> (&'static str, Scalar) {
        match self {
            Self::IndexOf => ("index", Scalar::Integer),
            Self::Count => ("count", Scalar::Integer),
            _ => ("text", Scalar::Text),
        }
    }
    pub fn validate_literal(self, key: &str, value: Argument<'_>) -> Result<(), Error> {
        match (key, value) {
            ("side", Argument::Text("left" | "right")) if self == Self::Pad => Ok(()),
            (_, Argument::Integer(n)) if self.input_type(key) == Some(Scalar::Integer) => {
                if n < 0 {
                    Err(Error::Invalid)
                } else if n > MAX_BYTES as i64 {
                    Err(Error::Limit)
                } else {
                    Ok(())
                }
            }
            (_, Argument::Text(t)) if self.input_type(key) == Some(Scalar::Text) => {
                if t.len() > MAX_BYTES {
                    return Err(Error::Limit);
                }
                if key == "needle" && t.is_empty() || key == "pad" && t.chars().count() != 1 {
                    return Err(Error::Invalid);
                }
                Ok(())
            }
            _ => Err(Error::Invalid),
        }
    }
    pub fn evaluate(self, args: &[Argument<'_>]) -> Result<ResultValue, Error> {
        if args.len() != self.keys().len() {
            return Err(Error::Invalid);
        }
        for (key, value) in self.keys().iter().zip(args) {
            self.validate_literal(key, *value)?;
        }
        use Argument::{Integer, Text};
        let result = match (self, args) {
            (Self::Substring, [Text(t), Integer(start), Integer(count)]) => {
                let (start, count) = (*start as usize, *count as usize);
                let len = t.chars().count();
                if start > len || count > len - start {
                    return Err(Error::Invalid);
                }
                ResultValue::Text(t.chars().skip(start).take(count).collect())
            }
            (Self::IndexOf, [Text(t), Text(n)]) => {
                ResultValue::Integer(t.find(n).map_or(-1, |i| t[..i].chars().count() as i64))
            }
            (Self::Count, [Text(t), Text(n)]) => ResultValue::Integer(t.matches(n).count() as i64),
            (Self::Repeat, [Text(t), Integer(n)]) => {
                if t.len()
                    .checked_mul(*n as usize)
                    .is_none_or(|size| size > MAX_BYTES)
                {
                    return Err(Error::Limit);
                }
                ResultValue::Text(t.repeat(*n as usize))
            }
            (Self::Pad, [Text(t), Integer(width), Text(pad), Text(side)]) => {
                let missing = (*width as usize).saturating_sub(t.chars().count());
                let size = pad
                    .len()
                    .checked_mul(missing)
                    .and_then(|n| n.checked_add(t.len()))
                    .ok_or(Error::Limit)?;
                if size > MAX_BYTES {
                    return Err(Error::Limit);
                }
                let mut output = String::with_capacity(size);
                if *side == "right" {
                    output.push_str(t);
                }
                for _ in 0..missing {
                    output.push_str(pad);
                }
                if *side == "left" {
                    output.push_str(t);
                }
                ResultValue::Text(output)
            }
            _ => return Err(Error::Invalid),
        };
        Ok(result)
    }
    pub fn validate_bindings(
        self,
        id: &str,
        version: u32,
        bindings: &Bindings,
    ) -> Result<(), EditError> {
        let fields =
            lensweft_catalog::v37_text_fields(id, version).ok_or(EditError::InvalidBinding)?;
        let (out, kind) = self.output();
        if fields.len() != self.keys().len() + 1
            || bindings.inputs.len() != self.keys().len()
            || bindings.outputs.len() != 1
            || !fields.iter().any(|f| {
                f.key == out
                    && f.role == Role::Output
                    && f.required
                    && matches!(
                        (&f.ty, kind),
                        (FieldType::Text, Scalar::Text) | (FieldType::Integer, Scalar::Integer)
                    )
            })
        {
            return Err(EditError::InvalidBinding);
        }
        let destination = bindings.outputs.get(out).ok_or(EditError::InvalidBinding)?;
        for &key in self.keys() {
            if !fields.iter().any(|field| {
                field.role == Role::Input && field.key == key && field.required
                    && match self.input_type(key) {
                        Some(Scalar::Text) => field.ty == FieldType::Text && field.choices == Choices::Unspecified,
                        Some(Scalar::Integer) => field.ty == FieldType::Integer && field.choices == Choices::Unspecified,
                        None if key == "side" => field.ty == FieldType::Text && matches!(&field.choices, Choices::Known(sides) if *sides == lensweft_catalog::TEXT_PAD_SIDES),
                        _ => false,
                    }
            }) {
                return Err(EditError::InvalidBinding);
            }
        }
        let mut args = Vec::with_capacity(self.keys().len());
        let mut unresolved = false;
        for &key in self.keys() {
            let val = match bindings.inputs.get(key).ok_or(EditError::InvalidBinding)? {
                Input::Text(t) => Argument::Text(t),
                Input::Integer(n) => Argument::Integer(*n),
                Input::Variable(source)
                    if self.input_type(key).is_some() && source != destination =>
                {
                    unresolved = true;
                    continue;
                }
                _ => return Err(EditError::InvalidBinding),
            };
            self.validate_literal(key, val)
                .map_err(|_| EditError::InvalidBinding)?;
            args.push(val);
        }
        // Validate independently known slice limits even when one operand is a ref.
        if self == Self::Substring {
            let len = match bindings.inputs.get("text") {
                Some(Input::Text(t)) => t.chars().count() as i64,
                _ => MAX_BYTES as i64,
            };
            let start = match bindings.inputs.get("start") {
                Some(Input::Integer(n)) => *n,
                _ => 0,
            };
            let count = match bindings.inputs.get("count") {
                Some(Input::Integer(n)) => *n,
                _ => 0,
            };
            if start > len || count > len - start {
                return Err(EditError::InvalidBinding);
            }
        }
        if !unresolved {
            self.evaluate(&args)
                .map_err(|_| EditError::InvalidBinding)?;
        }
        Ok(())
    }
}
