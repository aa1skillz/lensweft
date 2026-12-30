//! Structured Text for system.log@1 and Call Text arguments. No parsing, interpolation or name lookup.
//! Text is verbatim (including braces), Integer is signed base ten without
//! grouping, Boolean is "true" or "false", Date is YYYY-MM-DD. RowCount
//! explicitly selects the decimal row count, never any table contents.
//! Rendered UTF-8 is limited to 8192 bytes. Overflow fails before publication.
use crate::{Bindings, CatalogAction, EditError, Id, Scalar, SET_VARIABLE_TEXT_MAX_BYTES};

pub const MAX_MESSAGE_PARTS: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MessagePart {
    Literal(String),
    Text(Id),
    Integer(Id),
    Boolean(Id),
    Date(Id),
    RowCount(Id),
}

impl MessagePart {
    pub fn reference(&self) -> Option<(&Id, Scalar)> {
        Some(match self {
            Self::Literal(_) => return None,
            Self::Text(id) => (id, Scalar::Text),
            Self::Integer(id) => (id, Scalar::Integer),
            Self::Boolean(id) => (id, Scalar::Boolean),
            Self::Date(id) => (id, Scalar::Date),
            Self::RowCount(id) => (id, Scalar::DataTable),
        })
    }

    pub(crate) fn rebind(&mut self, copies: &std::collections::HashMap<&Id, &Id>) {
        let id = match self {
            Self::Literal(_) => return,
            Self::Text(id)
            | Self::Integer(id)
            | Self::Boolean(id)
            | Self::Date(id)
            | Self::RowCount(id) => id,
        };
        if let Some(copy) = copies.get(&*id) {
            *id = (*copy).clone();
        }
    }
}

impl CatalogAction {
    /// Use with Action::Catalog or Binding::Catalog. A pure literal still
    /// uses Action::Log. Document admission checks IDs, types and availability.
    pub fn log_parts(parts: Vec<MessagePart>) -> Result<Box<Self>, EditError> {
        validate_parts(&parts)?;
        Ok(Box::new(Self {
            id: "system.log",
            version: 1,
            bindings: Bindings::default(),
            sort_columns: None,
            text_parts: Some(parts),
        }))
    }

    /// A structured message replaces the ordinary message input.
    pub fn message_parts(&self) -> Option<&[MessagePart]> {
        self.text_parts.as_deref()
    }
}

pub(super) fn validate_parts(parts: &[MessagePart]) -> Result<(), EditError> {
    if parts.len() > MAX_MESSAGE_PARTS || !parts.iter().any(|part| part.reference().is_some()) {
        return Err(EditError::InvalidBinding);
    }
    let mut remaining = SET_VARIABLE_TEXT_MAX_BYTES;
    for part in parts {
        if let MessagePart::Literal(text) = part {
            remaining = remaining
                .checked_sub(text.len())
                .ok_or(EditError::InvalidBinding)?;
        }
    }
    Ok(())
}

impl crate::Input {
    /// Every read in argument order, including repeated references.
    pub fn call_sources(&self) -> impl Iterator<Item = &Id> {
        let (single, parts) = match self {
            Self::Variable(id) => (Some(id), &[][..]),
            Self::TextParts(parts) => (None, parts.as_slice()),
            _ => (None, &[][..]),
        };
        single.into_iter().chain(
            parts
                .iter()
                .filter_map(|part| part.reference().map(|(id, _)| id)),
        )
    }
}
