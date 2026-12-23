//! V35 canonical pure Text comparison. This is a coordinator leaf, not an
//! independent workflow executor or an authority to read any external data.
use crate::portable_text::Error;
use lensweft_catalog::{text_compare_fields, TEXT_COMPARE_ID, TEXT_COMPARE_MAX_BYTES};

pub(super) struct MemoryTextCompare;

impl MemoryTextCompare {
    pub(super) fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        if (id, version) != (TEXT_COMPARE_ID, 1) || text_compare_fields().is_none() {
            return Err(Error::Unsupported);
        }
        Ok(Self)
    }

    pub(super) fn input_keys(&self) -> &'static [&'static str] {
        &["left", "right", "operator"]
    }

    pub(super) fn validate_operator(key: &str) -> Result<(), Error> {
        match key {
            "eq" | "ne" | "contains" | "starts_with" | "ends_with" => Ok(()),
            _ => Err(Error::InvalidBinding),
        }
    }

    pub(super) fn execute(
        &self,
        inputs: &[&str],
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        check()?;
        let [left, right, operator] = inputs else {
            return Err(Error::InvalidBinding);
        };
        if left.len() > TEXT_COMPARE_MAX_BYTES || right.len() > TEXT_COMPARE_MAX_BYTES {
            return Err(Error::TooLarge);
        }
        // str methods compare valid Unicode sequences exactly, without
        // normalization, case folding, trimming, locale rules or coercion.
        let result = match *operator {
            "eq" => left == right,
            "ne" => left != right,
            "contains" => left.contains(right),
            "starts_with" => left.starts_with(right),
            "ends_with" => left.ends_with(right),
            _ => return Err(Error::InvalidBinding),
        };
        check()?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_wait::WaitError;
    use std::cell::Cell;

    #[test]
    fn exact_compare_is_bounded_and_never_normalizes() {
        let op = MemoryTextCompare::resolve(TEXT_COMPARE_ID, 1).unwrap();
        for (left, right, operator, expected) in [
            ("é", "e\u{301}", "eq", false),
            ("Đơn", "đơn", "ne", true),
            (" A/B ", "A/B", "contains", true),
            (" a", "a", "starts_with", false),
            ("á\r\n", "\r\n", "ends_with", true),
            ("", "", "eq", true),
            ("", "x", "contains", false),
            ("", "", "contains", true),
            ("a", "", "starts_with", true),
            ("a", "", "ends_with", true),
        ] {
            assert_eq!(
                op.execute(&[left, right, operator], || Ok(())),
                Ok(expected)
            );
        }
        let exact = "é".repeat(TEXT_COMPARE_MAX_BYTES / 2);
        let oversized = format!("{exact}x");
        assert_eq!(op.execute(&[&exact, &exact, "eq"], || Ok(())), Ok(true));
        assert_eq!(
            op.execute(&[&oversized, "", "contains"], || Ok(())),
            Err(Error::TooLarge)
        );
        assert_eq!(
            op.execute(&["", &oversized, "eq"], || Ok(())),
            Err(Error::TooLarge)
        );
        assert_eq!(
            op.execute(&["x", "x", "EQ"], || Ok(())),
            Err(Error::InvalidBinding)
        );
        assert_eq!(
            op.execute(&["x", "x"], || Ok(())),
            Err(Error::InvalidBinding)
        );
        assert!(MemoryTextCompare::resolve(TEXT_COMPARE_ID, 2).is_err());
        assert!(MemoryTextCompare::resolve("text.trim", 1).is_err());
    }

    #[test]
    fn comparison_checks_the_same_budget_before_and_after_computation() {
        let op = MemoryTextCompare::resolve(TEXT_COMPARE_ID, 1).unwrap();
        let checks = Cell::new(0);
        let result = op.execute(&["x", "x", "eq"], || {
            checks.set(checks.get() + 1);
            if checks.get() == 2 {
                Err(Error::Wait(WaitError::Stopped))
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err(Error::Wait(WaitError::Stopped)));
        assert_eq!(checks.get(), 2);
    }
}
