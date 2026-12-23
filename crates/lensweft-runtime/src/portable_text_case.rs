//! Exact V36 Text Case only. The coordinator owns current typed source
//! availability, shared budget and publication; this leaf only returns pending
//! Text. Length is not admitted without canonical writable Integer support.
use crate::portable_text::Error;
use lensweft_catalog::{text_transform_fields, TEXT_CASE_MODES, TEXT_TRANSFORM_MAX_BYTES};

pub struct TextCaseV1(());

impl TextCaseV1 {
    pub fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        if (id, version) != ("text.case", 1) || text_transform_fields(id, version).is_none() {
            return Err(Error::Unsupported);
        }
        Ok(Self(()))
    }

    pub fn execute(
        &self,
        source: &str,
        setting: &str,
        check: impl Fn() -> Result<(), Error>,
    ) -> Result<String, Error> {
        check()?;
        if !TEXT_CASE_MODES.contains(&setting) {
            return Err(Error::InvalidBinding);
        }
        if source.len() > TEXT_TRANSFORM_MAX_BYTES {
            return Err(Error::TooLarge);
        }
        // Exact original V36 Unicode default mapping (including final
        // sigma) without locale or normalization.
        let mapped = if setting == "upper" {
            source.to_uppercase()
        } else {
            source.to_lowercase()
        };
        if mapped.len() > TEXT_TRANSFORM_MAX_BYTES {
            return Err(Error::TooLarge);
        }
        check()?;
        Ok(mapped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_case_uses_original_unicode_mapping_and_closed_bounds() {
        let op = TextCaseV1::resolve("text.case", 1).unwrap();
        assert_eq!(
            op.execute(" Straße \r\n", "upper", || Ok(())).unwrap(),
            " STRASSE \r\n"
        );
        assert_eq!(op.execute("ΟΣ", "lower", || Ok(())).unwrap(), "ος");
        assert_eq!(op.execute("", "upper", || Ok(())).unwrap(), "");
        assert_eq!(
            op.execute("e\u{301}", "upper", || Ok(())).unwrap(),
            "E\u{301}"
        );
        assert_eq!(
            op.execute("abc", "UPPER", || Ok(())),
            Err(Error::InvalidBinding)
        );
        assert_eq!(
            op.execute(
                &"x".repeat(TEXT_TRANSFORM_MAX_BYTES + 1),
                "upper",
                || Ok(())
            ),
            Err(Error::TooLarge)
        );
        // U+0390 grows from 2 bytes into 6 under Unicode uppercase.
        assert_eq!(
            op.execute(&"ΐ".repeat(TEXT_TRANSFORM_MAX_BYTES / 2), "upper", || Ok(
                ()
            )),
            Err(Error::TooLarge)
        );
        assert!(matches!(
            TextCaseV1::resolve("text.case", 2),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            TextCaseV1::resolve("text.length", 1),
            Err(Error::Unsupported)
        ));
    }
}
