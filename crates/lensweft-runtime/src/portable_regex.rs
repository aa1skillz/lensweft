//! Standalone exact Regex @1 pure lower adapter. The current coordinator
//! supplies already resolved typed Text and owns dispatch, availability,
//! the original shared deadline, result charging, and atomic publication.
//! No generic List admission, host access, or workflow mutation.
use crate::portable_text::Error;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
mod regex_text;
pub(crate) use regex_text::MAX_PATTERN_BYTES;

/// Opaque exact descriptor admission, not a coordinator RunVisit.
pub struct RegexTextV1(());

impl RegexTextV1 {
    pub fn resolve(id: &str, version: u32) -> Result<Self, Error> {
        if (id, version) != ("text.regex", 1) {
            return Err(Error::Unsupported);
        }
        let entry = resolve(id, Some(version)).map_err(|_| Error::Unsupported)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(Error::Unsupported);
        };
        if descriptor.effect != Effect::Pure
            || !descriptor.capabilities.is_empty()
            || descriptor.fields.len() != 3
        {
            return Err(Error::Unsupported);
        }
        for (role, key, ty) in [
            (Role::Input, "text", FieldType::Text),
            (Role::Input, "pattern", FieldType::Text),
            (Role::Output, "matches", FieldType::List),
        ] {
            if !descriptor.fields.iter().any(|field| {
                field.role == role
                    && field.key == key
                    && field.ty == ty
                    && field.required
                    && field.choices == Choices::Unspecified
            }) {
                return Err(Error::Unsupported);
            }
        }
        Ok(Self(()))
    }

    pub fn input_keys(&self) -> &'static [&'static str] {
        &["text", "pattern"]
    }

    pub fn output_key(&self) -> &'static str {
        "matches"
    }

    /// Pure pending ordered List<Text>, never published or interpreted as
    /// a generic host List. The exact original pinned evaluator owns all
    /// grammar/count/UTF-8 and stop/deadline checks.
    pub fn execute(
        &self,
        text: &str,
        pattern: &str,
        check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Vec<String>, Error> {
        regex_text::whole_matches(text, pattern, check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_catalog_identity_uses_original_bounded_text_match_kernel() {
        let adapter = RegexTextV1::resolve("text.regex", 1).unwrap();
        assert_eq!(adapter.input_keys(), ["text", "pattern"]);
        assert_eq!(adapter.output_key(), "matches");
        assert_eq!(
            adapter
                .execute("Đơn abc ab", "(a)(b)c?", || Ok(()))
                .unwrap(),
            ["abc", "ab"]
        );
        assert_eq!(adapter.execute("é", "", || Ok(())).unwrap(), ["", ""]);
        assert!(matches!(
            RegexTextV1::resolve("text.regex", 2),
            Err(Error::Unsupported)
        ));
        assert!(matches!(
            RegexTextV1::resolve("text.split", 1),
            Err(Error::Unsupported)
        ));
    }
}
