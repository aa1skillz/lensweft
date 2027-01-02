//! Bounded, display-only previews. Never write these back to the workflow.
use serde_json::Value;

use crate::catalog::{Locale, fold_search};
const MAX_PARSE: usize = 8192;

fn hidden(locale: Locale) -> &'static str {
    match locale {
        Locale::En => "Hidden",
        Locale::Vi => "Đã ẩn",
    }
}
fn oversized(locale: Locale) -> &'static str {
    match locale {
        Locale::En => "Too large to preview",
        Locale::Vi => "Quá lớn để xem trước",
    }
}

pub(in crate::studio) fn is_secret(name: &str) -> bool {
    let folded = fold_search(name);
    let words = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    let plain = words.concat();
    if matches!(
        plain.as_str(),
        "totaltokens" | "tokensused" | "tokencount" | "tokens" | "secretary" | "author"
    ) {
        return false;
    }
    words
        .iter()
        .any(|word| matches!(*word, "pin" | "otp" | "pwd" | "secret" | "token" | "matma"))
        || words.windows(2).any(|pair| pair == ["mat", "ma"])
        || [
            "authorization",
            "cookie",
            "khoabimat",
            "apikey",
            "password",
            "passwd",
            "passcode",
            "passphrase",
            "bearer",
            "privatekey",
            "accesskey",
            "credential",
            "matkhau",
            "accesstoken",
            "refreshtoken",
            "authtoken",
            "clientsecret",
            "secretkey",
        ]
        .iter()
        .any(|word| plain.contains(word))
        || plain.ends_with("token")
        || plain.ends_with("secret")
}

// Only inspect key positions in unstructured text. Resolve escaped key letters
// without interpreting path separators as JSON string escapes.
fn private_assignment(text: &str) -> bool {
    if !text.contains([':', '=', '\\']) {
        return false;
    }
    let mut decoded = text.to_owned();
    for _ in 0..6 {
        if !decoded.contains('\\') {
            break;
        }
        let mut rest = decoded.as_str();
        let mut next = String::new();
        while let Some((head, tail)) = rest.split_once('\\') {
            next.push_str(head);
            rest = tail;
            if let Some(hex) = tail.strip_prefix('u').and_then(|t| t.get(..4))
                && let Ok(code) = u32::from_str_radix(hex, 16)
                && let Some(c) = char::from_u32(code)
            {
                next.push(c);
                rest = &tail[5..];
            }
        }
        next.push_str(rest);
        decoded = next;
    }
    let mut previous: &str = "";
    for part in decoded.split([':', '=']) {
        if is_secret(previous)
            || (["name", "key", "header"].iter().any(|n| {
                previous
                    .trim_matches(|c: char| c.is_whitespace() || c == '"')
                    .eq_ignore_ascii_case(n)
            }) && is_secret(part.split(',').next().unwrap_or_default()))
        {
            return true;
        }
        previous = part
            .rsplit(['{', '[', ',', ';', '&'])
            .next()
            .unwrap_or_default();
    }
    false
}

/// A byte budget includes the ellipsis. Stop walking as soon as it is spent.
struct Preview {
    text: String,
    limit: usize,
    locale: Locale,
    protected: bool,
}

impl Preview {
    fn push(&mut self, part: &str) -> Option<()> {
        let room = self.limit - self.text.len();
        self.text
            .push_str(&part[..part.floor_char_boundary(room.min(part.len()))]);
        (part.len() <= room).then_some(())
    }

    fn finish(mut self, clipped: bool) -> String {
        if clipped && self.limit >= '…'.len_utf8() {
            self.text
                .truncate(self.text.floor_char_boundary(self.limit - '…'.len_utf8()));
            self.text.push('…');
        }
        self.text
    }

    fn value(&mut self, value: &Value, depth: usize) -> Option<()> {
        if self.text.len() >= self.limit {
            return None;
        }
        if depth >= 24 {
            self.protected = true;
            return self.push(&format!("\"{}\"", oversized(self.locale)));
        }
        match value {
            Value::Object(fields) => {
                if fields.len() > MAX_PARSE {
                    self.protected = true;
                    return self.push(&format!("\"{}\"", oversized(self.locale)));
                }
                let named_secret = fields.iter().any(|(key, v)| {
                    ["name", "key", "header"]
                        .iter()
                        .any(|n| key.eq_ignore_ascii_case(n))
                        && v.as_str()
                            .is_some_and(|s| s.len() > MAX_PARSE || is_secret(s))
                });
                self.push("{")?;
                for (index, (key, child)) in fields.iter().enumerate() {
                    if index > 0 {
                        self.push(", ")?;
                    }
                    if key.len() > self.limit - self.text.len() {
                        return None;
                    }
                    self.push(&Value::String(key.clone()).to_string())?;
                    self.push(": ")?;
                    if is_secret(key) || (named_secret && key.eq_ignore_ascii_case("value")) {
                        self.protected = true;
                        self.push(&format!("\"{}\"", hidden(self.locale)))?;
                    } else {
                        self.value(child, depth + 1)?;
                    }
                }
                self.push("}")
            }
            Value::Array(items) => {
                self.push("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        self.push(", ")?;
                    }
                    self.value(item, depth + 1)?;
                }
                self.push("]")
            }
            Value::String(text) => {
                if text.len() > MAX_PARSE {
                    self.protected = true;
                    return self.push(&format!("\"{}\"", oversized(self.locale)));
                }
                if text.trim_start().starts_with(['{', '[', '"'])
                    && let Ok(inner) = serde_json::from_str::<Value>(text)
                {
                    return self.value(&inner, depth + 1);
                }
                if private_assignment(text) {
                    self.protected = true;
                    return self.push(&format!("\"{}\"", hidden(self.locale)));
                }
                if text.len() > self.limit - self.text.len() {
                    return None;
                }
                self.push(&value.to_string())
            }
            _ => self.push(&value.to_string()),
        }
    }
}

pub(in crate::studio) fn safe_json(value: &Value, limit: usize, locale: Locale) -> String {
    let mut preview = Preview {
        text: String::new(),
        limit,
        locale,
        protected: false,
    };
    let clipped = preview.value(value, 0).is_none();
    preview.finish(clipped)
}

/// A saved editor would reveal the original source, including duplicate keys.
/// Inspect the source as well as the parsed object before offering that editor.
pub(in crate::studio) fn needs_mask(text: &str) -> bool {
    if text.len() > MAX_PARSE || private_assignment(text) {
        return true;
    }
    if text.trim_start().starts_with(['{', '[', '"'])
        && let Ok(value) = serde_json::from_str::<Value>(text)
    {
        let mut preview = Preview {
            text: String::new(),
            limit: MAX_PARSE * 6,
            locale: Locale::En,
            protected: false,
        };
        return preview.value(&value, 0).is_none() || preview.protected;
    }
    false
}

pub(in crate::studio) fn safe_json_text(text: &str, limit: usize, locale: Locale) -> String {
    if text.len() <= MAX_PARSE
        && text.trim_start().starts_with(['{', '[', '"'])
        && let Ok(value) = serde_json::from_str::<Value>(text)
    {
        return safe_json(&value, limit, locale);
    }
    let shown = if text.len() > MAX_PARSE {
        oversized(locale)
    } else if private_assignment(text) {
        hidden(locale)
    } else {
        text
    };
    let mut preview = Preview {
        text: String::new(),
        limit,
        locale,
        protected: false,
    };
    let clipped = preview.push(shown).is_none();
    preview.finish(clipped)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn masks_nested_fields_and_encoded_objects() {
        let inner = json!({"rows":[{"access_token":"CANARY","city":"Paris"}]});
        for value in [
            inner.clone(),
            json!(inner.to_string()),
            json!(json!(inner.to_string()).to_string()),
        ] {
            let shown = safe_json(&value, 400, Locale::En);
            assert!(!shown.contains("CANARY"));
            assert!(shown.contains("Paris") && shown.contains("Hidden"));
        }
    }

    #[test]
    fn handles_escaped_duplicate_keys_and_invalid_pastes() {
        for text in [
            r#"{"p\u0077d":"CANARY","pwd":"CANARY2"}"#,
            "Mật khẩu: CANARY",
            r#"{"Authorization":"CANARY""#,
            r#"{"khóa bí mật":"CANARY","cookie":"CANARY"}"#,
        ] {
            assert!(!safe_json_text(text, 128, Locale::En).contains("CANARY"));
        }
        assert_eq!(
            safe_json_text("ordinary text", 128, Locale::En),
            "ordinary text"
        );
    }

    #[test]
    fn oversized_strings_are_bounded_before_encoding() {
        let value = Value::String("x".repeat(5_000_000));
        let start = std::time::Instant::now();
        let shown = safe_json(&value, 80, Locale::En);
        eprintln!("large JSON preview {:?}", start.elapsed());
        assert!(shown.len() <= 80);
        assert!(safe_json_text(value.as_str().unwrap(), 80, Locale::En).len() <= 80);
    }
    #[test]
    fn secret_pairs_keep_the_name_only() {
        for field in ["key", "header", "name"] {
            let text = safe_json(
                &json!([{(field):"Authorization","value":"Bearer CANARY"}]),
                200,
                Locale::En,
            );
            assert!(needs_mask(
                &json!([{(field):"Authorization","value":"Bearer CANARY"}]).to_string()
            ));
            assert!(text.contains("Authorization") && !text.contains("CANARY"));
        }
    }
    #[test]
    fn names_respect_boundaries() {
        for name in [
            "khoá bí mật",
            "khóa bí mật",
            "passphrase",
            "bearer",
            "otp",
            "PIN code",
            "apiKey",
            "access_token",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in [
            "Format match",
            "total_tokens",
            "tokens used",
            "Secretary",
            "Author",
            "shipping",
            "hotpot",
        ] {
            assert!(!is_secret(name), "{name}");
        }
    }
    #[test]
    fn pasted_text_uses_key_syntax() {
        for text in ["[URGENT] Order 1001", r"C:\Data\a.csv", "secret words"] {
            assert_eq!(safe_json_text(text, 200, Locale::En), text);
        }
        for text in [
            "access_token=CANARY",
            r#"HTTP 200 {\"access_token\":\"CANARY\"}"#,
            r"p\u0077d=CANARY",
        ] {
            assert!(!safe_json_text(text, 200, Locale::En).contains("CANARY"));
        }
    }
    #[test]
    fn vietnamese_preview_distinguishes_size_from_secrets() {
        assert_eq!(safe_json_text("pwd=abc", 80, Locale::Vi), "Đã ẩn");
        assert_eq!(
            safe_json_text(&"x".repeat(9000), 80, Locale::Vi),
            "Quá lớn để xem trước"
        );
    }
}
