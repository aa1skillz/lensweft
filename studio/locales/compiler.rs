//! Build-time only. An array of pairs keeps duplicates visible to the validator.
//! Do not parse resources or consult the OS locale in a GPUI frame.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

type Resources = BTreeMap<String, Option<String>>;

fn parse(input: &str) -> Result<Resources, String> {
    let pairs: Vec<(String, Option<String>)> =
        serde_json::from_str(input).map_err(|e| e.to_string())?;
    let mut out = Resources::new();
    for (key, value) in pairs {
        if !key.starts_with(|c: char| c.is_ascii_uppercase())
            || !key.bytes().all(|c| c.is_ascii_alphanumeric())
            || matches!(key.as_str(), "Source" | "Self")
        {
            return Err(format!("invalid message key: {key:?}"));
        }
        if value.as_ref().is_some_and(|s| s.trim().is_empty()) {
            return Err(format!("blank message: {key}"));
        }
        if out.insert(key.clone(), value).is_some() {
            return Err(format!("duplicate message: {key}"));
        }
    }
    Ok(out)
}

// Only named fields. No positional arguments, formatting directives, or code.
fn arguments(mut s: &str) -> Result<BTreeSet<&str>, String> {
    let mut names = BTreeSet::new();
    while let Some(pos) = s.find(['{', '}']) {
        let Some((name, rest)) = s[pos..].strip_prefix('{').and_then(|s| s.split_once('}')) else {
            return Err("unmatched brace".into());
        };
        if !name.starts_with(|c: char| c.is_ascii_lowercase())
            || !name.bytes().all(|c| c.is_ascii_lowercase() || c == b'_')
        {
            return Err(format!("invalid argument: {name:?}"));
        }
        names.insert(name);
        s = rest;
    }
    Ok(names)
}

pub fn compile(english: &str, vietnamese: &str) -> Result<String, String> {
    let en = parse(english)?;
    let vi = parse(vietnamese)?;
    for key in en.keys().chain(vi.keys()) {
        if !en.contains_key(key) || !vi.contains_key(key) {
            return Err(format!("missing or unknown key: {key}"));
        }
    }
    let mut keys = String::new();
    let mut labels = String::new();
    let mut patterns = String::new();
    for (key, text) in &en {
        let text = text
            .as_deref()
            .ok_or_else(|| format!("missing English: {key}"))?;
        // Only an explicit null in a secondary catalog requests fallback.
        let translated = vi[key].as_deref().unwrap_or(text);
        let args = arguments(text).map_err(|e| format!("en {key}: {e}"))?;
        if args != arguments(translated).map_err(|e| format!("vi {key}: {e}"))? {
            return Err(format!("different arguments: {key}"));
        }
        if args.is_empty() {
            writeln!(keys, "{key},").unwrap();
            writeln!(
                labels,
                "Msg::{key} => self.select({text:?}, {translated:?}),"
            )
            .unwrap();
        } else {
            // Pattern's handwritten struct variants type-check the canonical
            // argument set. Rust format! handles reordering; data is never parsed.
            let fields = args.into_iter().collect::<Vec<_>>().join(",");
            writeln!(
                patterns,
                "Pattern::{key} {{ {fields} }} => match self {{
                Locale::En => format!({text:?}), Locale::Vi => format!({translated:?}),
            }},"
            )
            .unwrap();
        }
    }
    Ok(format!(
        r#"
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Msg {{
            // R3 titles come directly from approved action resources.
            Source(&'static str, &'static str),
            {keys}
        }}
        impl Locale {{
            pub fn label(self, key: Msg) -> &'static str {{
                match key {{
                    Msg::Source(en, vi) => self.select(en, vi),
                    {labels}
                }}
            }}
            pub fn format(self, pattern: Pattern) -> String {{
                match pattern {{ {patterns} }}
            }}
        }}
    "#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_missing_unknown_blank_and_invalid_keys() {
        let single = r#"[["Stop","Stop"]]"#;
        for invalid in [
            r#"[["Stop","A"],["Stop","B"]]"#,
            "[]",
            r#"[["Stop"," "]]"#,
            r#"[["Stop","A"],["Resume","B"]]"#,
            r#"[["Stop!","X"]]"#,
        ] {
            assert!(compile(single, invalid).is_err());
            assert!(compile(invalid, single).is_err());
        }
        assert!(compile(r#"[["Stop",null]]"#, single).is_err());
        assert!(
            compile(single, r#"[["Stop",null]]"#)
                .unwrap()
                .contains(r#"self.select("Stop", "Stop")"#)
        );
    }

    #[test]
    fn rejects_placeholder_drift_and_permits_reordering() {
        let english = r#"[["Example","{source}: {count}"]]"#;
        for invalid in [
            "{source}",
            "{source} {count} {extra}",
            "{count} {source",
            "{count} {source:?}",
            "{count} {}",
            "{source} {0}",
            "{source} {count}}",
        ] {
            let vi = serde_json::to_string(&[("Example", invalid)]).unwrap();
            assert!(compile(english, &vi).is_err(), "{invalid}");
        }
        assert!(compile(english, r#"[["Example","{count} ({source})"]]"#).is_ok());
    }
}
