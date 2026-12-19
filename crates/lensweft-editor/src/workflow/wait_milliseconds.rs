//! The bounded literal for `system.wait@2.in.duration` only. No timer or clock.

/// Whole milliseconds for the versioned authoring profile, not v1 Duration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitDurationMillis(u32);

impl WaitDurationMillis {
    pub const MAX: u32 = 86_400_000;

    pub const fn new(millis: u32) -> Option<Self> {
        if millis <= Self::MAX {
            Some(Self(millis))
        } else {
            None
        }
    }

    /// Exact unsigned decimal integer token. No signs, padding or coercion.
    pub fn from_wire(wire: &str) -> Option<Self> {
        if wire.is_empty()
            || wire.len() > 8
            || (wire.len() > 1 && wire.starts_with('0'))
            || !wire.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        wire.parse().ok().and_then(Self::new)
    }

    pub const fn millis(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::WaitDurationMillis;

    #[test]
    fn wait_milliseconds_uses_explicit_unsigned_literal_without_coercion() {
        for (wire, expected) in [("0", 0), ("1", 1), ("86400000", 86_400_000)] {
            assert_eq!(
                WaitDurationMillis::from_wire(wire).unwrap().millis(),
                expected
            );
        }
        assert!(WaitDurationMillis::new(86_400_001).is_none());
        for wire in [
            "",
            "-1",
            "-0",
            "+1",
            "01",
            " 1",
            "1 ",
            "1\n",
            "1.0",
            "1e0",
            "1E0",
            "８",
            "1_000",
            "86400001",
            "18446744073709551616",
        ] {
            assert!(WaitDurationMillis::from_wire(wire).is_none(), "{wire:?}");
        }
    }
}
