//! Explicit authoring-only Regex sample preview. No run admission, host values,
//! file access, publication, or workflow mutation.
use super::{MemoryStructured, StructuredOutput, TextError};

/// The same exact Regex V1 whole-match semantics as the pure executor.
/// A preview result is only a local sample, never evidence of Runtime admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegexSampleError {
    InvalidPattern,
    TooLarge,
    Unavailable,
}

pub const MAX_REGEX_SAMPLE_TEXT_BYTES: usize = crate::portable_text::MAX_TEXT_BYTES;
pub const MAX_REGEX_SAMPLE_PATTERN_BYTES: usize = super::structured::regex_sample_pattern_limit();

/// Evaluate only supplied in-memory literal samples. The existing bounded
/// automaton controls grammar, aggregate bytes, match count, cache and nesting.
/// Nothing resolves Workflow Input values or performs actual dispatch.
pub fn preview_regex_sample(text: &str, pattern: &str) -> Result<Vec<String>, RegexSampleError> {
    let adapter =
        MemoryStructured::resolve("text.regex", 1).map_err(|_| RegexSampleError::Unavailable)?;
    match adapter.execute(&[text, pattern], || Ok(())) {
        Ok(StructuredOutput::ListText(matches)) => Ok(matches),
        Err(TextError::InvalidBinding) => Err(RegexSampleError::InvalidPattern),
        Err(TextError::TooLarge) => Err(RegexSampleError::TooLarge),
        _ => Err(RegexSampleError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authoring_sample_uses_same_bounded_whole_match_semantics() {
        assert_eq!(
            preview_regex_sample("é abc ab e\u{301}", "(a)(b)c?").unwrap(),
            ["abc", "ab"]
        );
        assert_eq!(preview_regex_sample("é", "").unwrap(), ["", ""]);
        assert!(preview_regex_sample("ABC", "abc").unwrap().is_empty());
        assert_eq!(
            preview_regex_sample("x", "["),
            Err(RegexSampleError::InvalidPattern)
        );
        assert_eq!(
            preview_regex_sample(&"x".repeat(MAX_REGEX_SAMPLE_TEXT_BYTES + 1), "x"),
            Err(RegexSampleError::TooLarge)
        );
        assert_eq!(
            preview_regex_sample("x", &"x".repeat(MAX_REGEX_SAMPLE_PATTERN_BYTES + 1)),
            Err(RegexSampleError::TooLarge)
        );
        assert_eq!(
            preview_regex_sample(&"x".repeat(257), "x"),
            Err(RegexSampleError::TooLarge)
        );
    }
}
