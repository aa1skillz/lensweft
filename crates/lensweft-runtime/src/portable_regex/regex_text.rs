//! Approved V35 Regex @1 semantics: ordered nonoverlapping whole matches.
//! The pinned Rust regex automaton never invokes user code or accesses a host.
use crate::portable_text::{Error, MAX_TEXT_BYTES};
use regex::RegexBuilder;

pub(crate) const MAX_PATTERN_BYTES: usize = 1024;
const MAX_MATCHES: usize = 256;
// Additional compilation and cache ceilings bound pathological syntax/size
// without silently truncating any result or introducing a different grammar.
const COMPILE_BYTES: usize = 1024 * 1024;
const MAX_NESTING: u32 = 64;

pub(super) fn whole_matches(
    text: &str,
    pattern: &str,
    mut check: impl FnMut() -> Result<(), Error>,
) -> Result<Vec<String>, Error> {
    check()?;
    if text.len() > MAX_TEXT_BYTES || pattern.len() > MAX_PATTERN_BYTES {
        return Err(Error::TooLarge);
    }
    let compiled = RegexBuilder::new(pattern)
        .size_limit(COMPILE_BYTES)
        .dfa_size_limit(COMPILE_BYTES)
        .nest_limit(MAX_NESTING)
        .build();
    check()?;
    let regex = compiled.map_err(|error| match error {
        regex::Error::CompiledTooBig(_) => Error::TooLarge,
        _ => Error::InvalidBinding,
    })?;
    let mut result = Vec::new();
    let mut total = 0usize;
    // Find whole matches only, not captures. Empty matches use the pinned
    // engine's Unicode boundary progression and also consume one count.
    for matched in regex.find_iter(text) {
        check()?;
        if result.len() == MAX_MATCHES {
            return Err(Error::TooLarge);
        }
        let part = matched.as_str();
        total = total.checked_add(part.len()).ok_or(Error::TooLarge)?;
        if total > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        result.push(part.to_owned());
    }
    check()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_wait::WaitError;

    #[test]
    fn whole_matches_keep_order_unicode_and_do_not_flatten_captures() {
        for (text, pattern, expected) in [
            ("é a\u{301} 007", r"\p{L}+", vec!["é", "a"]),
            ("abc ab", "(a)(b)c?", vec!["abc", "ab"]),
            ("aaaaa", "aa", vec!["aa", "aa"]),
            ("é", "e\u{301}", vec![]),
            ("ab", "", vec!["", "", ""]),
            ("", "", vec![""]),
            ("ABC", "abc", vec![]),
        ] {
            assert_eq!(whole_matches(text, pattern, || Ok(())).unwrap(), expected);
        }
    }

    #[test]
    fn invalid_and_excessive_regex_is_refused_without_partial_matches() {
        for pattern in ["[", "(?=x)", r"(a)\1"] {
            assert_eq!(
                whole_matches("abc", pattern, || Ok(())),
                Err(Error::InvalidBinding)
            );
        }
        assert_eq!(
            whole_matches("x", &"x".repeat(MAX_PATTERN_BYTES + 1), || Ok(())),
            Err(Error::TooLarge)
        );
        assert_eq!(
            whole_matches(&"x".repeat(MAX_TEXT_BYTES + 1), "x", || Ok(())),
            Err(Error::TooLarge)
        );
        let exact = "x".repeat(MAX_MATCHES);
        assert_eq!(
            whole_matches(&exact, "x", || Ok(())).unwrap().len(),
            MAX_MATCHES
        );
        assert_eq!(
            whole_matches(&format!("{exact}x"), "x", || Ok(())),
            Err(Error::TooLarge)
        );
        let bytes = "é".repeat(MAX_TEXT_BYTES / 2);
        assert_eq!(whole_matches(&bytes, ".+", || Ok(())).unwrap(), [bytes]);
    }

    #[test]
    fn original_deadline_and_stop_are_rechecked_during_matching_and_after_compile() {
        let mut calls = 0;
        let result = whole_matches("abc abc", "abc", || {
            calls += 1;
            if calls == 4 {
                Err(Error::Wait(WaitError::Stopped))
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err(Error::Wait(WaitError::Stopped)));
        assert_eq!(calls, 4);
        let mut calls = 0;
        let result = whole_matches("x", "[", || {
            calls += 1;
            if calls == 2 {
                Err(Error::Wait(WaitError::TimedOut))
            } else {
                Ok(())
            }
        });
        assert_eq!(result, Err(Error::Wait(WaitError::TimedOut)));
    }
}
