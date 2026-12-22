use serde_json::Number;

use super::{WaitDurationMillis, MAX_WORKFLOW_BYTES};

/// The exact nonnegative integer carried by a Duration literal.
/// Unitless v1, Wait v2, Confirm v2 and Request Input v2 are distinct authoring profiles.
/// None grants execution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DurationLiteral {
    wire: Number,
    profile: DurationProfile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum DurationProfile {
    Unitless,
    Wait(WaitDurationMillis),
    Confirm(ConfirmTimeoutMillis),
    RequestInput(RequestInputTimeoutMillis),
}

/// Strictly positive milliseconds for Confirm v2, never a clock or a Wait value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfirmTimeoutMillis(u32);

impl ConfirmTimeoutMillis {
    pub const MAX: u32 = 86_400_000;

    pub const fn new(value: u32) -> Option<Self> {
        if value >= 1 && value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        // Same positive decimal grammar as the original Confirm-only profile.
        if value.len() > 8 || value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        value.parse().ok().and_then(Self::new)
    }

    pub const fn millis(self) -> u32 {
        self.0
    }
}

/// Strictly positive milliseconds for Request Input v2 authoring only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestInputTimeoutMillis(u32);

impl RequestInputTimeoutMillis {
    pub const MAX: u32 = 86_400_000;

    pub const fn new(value: u32) -> Option<Self> {
        if value >= 1 && value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    pub(super) fn from_wire(value: &str) -> Option<Self> {
        if value.len() > 8 || value.starts_with('0') || !value.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        value.parse().ok().and_then(Self::new)
    }

    pub const fn millis(self) -> u32 {
        self.0
    }
}

impl DurationLiteral {
    pub fn from_wire(wire: &str) -> Option<Self> {
        if wire.is_empty()
            || wire.len() > MAX_WORKFLOW_BYTES
            || (wire.len() > 1 && wire.starts_with('0'))
            || !wire.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        serde_json::from_str(wire).ok().map(|wire| Self {
            wire,
            profile: DurationProfile::Unitless,
        })
    }

    /// Construct the versioned Wait v2 authoring literal, not a v1 value.
    pub fn from_millis(value: WaitDurationMillis) -> Self {
        Self {
            wire: Number::from(value.millis()),
            profile: DurationProfile::Wait(value),
        }
    }

    pub const fn milliseconds(&self) -> Option<WaitDurationMillis> {
        if let DurationProfile::Wait(value) = self.profile {
            Some(value)
        } else {
            None
        }
    }

    pub fn from_confirm_timeout(value: ConfirmTimeoutMillis) -> Self {
        Self {
            wire: Number::from(value.millis()),
            profile: DurationProfile::Confirm(value),
        }
    }

    pub const fn confirm_timeout(&self) -> Option<ConfirmTimeoutMillis> {
        if let DurationProfile::Confirm(value) = self.profile {
            Some(value)
        } else {
            None
        }
    }

    pub fn from_request_input_timeout(value: RequestInputTimeoutMillis) -> Self {
        Self {
            wire: Number::from(value.millis()),
            profile: DurationProfile::RequestInput(value),
        }
    }

    pub const fn request_input_timeout(&self) -> Option<RequestInputTimeoutMillis> {
        if let DurationProfile::RequestInput(value) = self.profile {
            Some(value)
        } else {
            None
        }
    }

    pub(crate) const fn is_unitless(&self) -> bool {
        matches!(self.profile, DurationProfile::Unitless)
    }

    pub fn as_wire(&self) -> &str {
        self.wire.as_str()
    }

    // The caller already used the v1 unsigned-integer projection.
    pub(super) fn from_validated_unsigned(number: &Number) -> Self {
        debug_assert!(number.as_str().bytes().all(|b| b.is_ascii_digit()));
        Self {
            wire: number.clone(),
            profile: DurationProfile::Unitless,
        }
    }

    pub(super) fn as_number(&self) -> &Number {
        &self.wire
    }
}
