use serde_json::Number;

use super::MAX_WORKFLOW_BYTES;

/// The exact nonnegative integer carried by an R3 v1 Duration literal.
/// No unit, timer conversion, default, or runtime capability is implied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DurationLiteral(Number);

impl DurationLiteral {
    pub fn from_wire(wire: &str) -> Option<Self> {
        if wire.is_empty()
            || wire.len() > MAX_WORKFLOW_BYTES
            || (wire.len() > 1 && wire.starts_with('0'))
            || !wire.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        serde_json::from_str(wire).ok().map(Self)
    }

    pub fn as_wire(&self) -> &str {
        self.0.as_str()
    }

    // The caller already used the v1 unsigned-integer projection.
    pub(super) fn from_validated_unsigned(number: &Number) -> Self {
        debug_assert!(number.as_str().bytes().all(|b| b.is_ascii_digit()));
        Self(number.clone())
    }

    pub(super) fn as_number(&self) -> &Number {
        &self.0
    }
}
