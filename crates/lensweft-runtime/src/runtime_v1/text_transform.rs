//! Exact V36 pure Text transformations; no host effects.
use super::Value;
use crate::portable_text::Error;
use lensweft_catalog::{text_transform_fields, TEXT_TRANSFORM_MAX_BYTES};
use lensweft_editor::Scalar;

pub(super) enum TextTransform {
    Length,
    Case(crate::portable_text_case::TextCaseV1),
}

impl TextTransform {
    pub(super) fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        text_transform_fields(id, version).ok_or(Error::Unsupported)?;
        match id {
            "text.length" => Ok(Self::Length),
            "text.case" => Ok(Self::Case(crate::portable_text_case::TextCaseV1::resolve(
                id, version,
            )?)),
            _ => Err(Error::Unsupported),
        }
    }
    pub(super) fn input_keys(&self) -> &'static [&'static str] {
        match self {
            Self::Length => &["text", "unit"],
            Self::Case(_) => &["text", "mode"],
        }
    }
    pub(super) fn output(&self) -> (&'static str, Scalar) {
        match self {
            Self::Length => ("length", Scalar::Integer),
            Self::Case(_) => ("text", Scalar::Text),
        }
    }
    pub(super) fn validate_setting(&self, setting: &str) -> Result<(), Error> {
        match (self, setting) {
            (Self::Length, "unicode_scalar") | (Self::Case(_), "upper" | "lower") => Ok(()),
            _ => Err(Error::InvalidBinding),
        }
    }
    pub(super) fn execute(
        &self,
        inputs: &[&str],
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<(Value, usize), Error> {
        check()?;
        let [source, setting] = inputs else {
            return Err(Error::InvalidBinding);
        };
        self.validate_setting(setting)?;
        if source.len() > TEXT_TRANSFORM_MAX_BYTES {
            return Err(Error::TooLarge);
        }
        let output = match self {
            Self::Length => {
                let count = i64::try_from(source.chars().count()).map_err(|_| Error::TooLarge)?;
                (Value::Integer(count), 8)
            }
            Self::Case(case) => {
                let mapped = case.execute(source, setting, &check)?;
                let size = mapped.len();
                (Value::Text(mapped), size)
            }
        };
        check()?;
        Ok(output)
    }
}
