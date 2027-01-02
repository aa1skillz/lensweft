//! Bounded, display-only previews. Never write these back to the workflow.
use serde_json::Value;

const HIDDEN: &str = "Hidden";
const MAX_PARSE: usize = 8192;

/// What is called like a secret is never shown, not even how long it is.
pub(in crate::studio) fn is_secret(name: &str) -> bool {
    let mut plain = name.to_lowercase();
    plain.retain(char::is_alphanumeric);
    [
        "token",
        "authorization",
        "cookie",
        "khoabimat",
        "matma",
        "apikey",
        "password",
        "passwd",
        "passcode",
        "pwd",
        "privatekey",
        "accesskey",
        "secret",
        "credential",
        "mậtkhẩu",
        "matkhau",
        "mậtmã",
        "khóabímật",
    ]
    .iter()
    .any(|word| plain.contains(word))
}

/// A byte budget includes the ellipsis. Stop walking as soon as it is spent.
struct Preview {
    text: String,
    limit: usize,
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
            return self.push("\"Hidden\"");
        }
        match value {
            Value::Object(fields) => {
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
                    if is_secret(key) {
                        self.push("\"Hidden\"")?;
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
                    return self.push("\"Hidden\"");
                }
                if text.trim_start().starts_with(['{', '[', '"']) {
                    return match serde_json::from_str::<Value>(text) {
                        Ok(inner) => self.value(&inner, depth + 1),
                        Err(_) => self.push("\"Hidden\""),
                    };
                }
                if is_secret(text) {
                    return self.push("\"Hidden\"");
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

pub(in crate::studio) fn safe_json(value: &Value, limit: usize) -> String {
    let mut preview = Preview {
        text: String::new(),
        limit,
    };
    let clipped = preview.value(value, 0).is_none();
    preview.finish(clipped)
}

pub(in crate::studio) fn safe_json_text(text: &str, limit: usize) -> String {
    if text.len() <= MAX_PARSE
        && let Ok(value) = serde_json::from_str::<Value>(text)
    {
        return safe_json(&value, limit);
    }
    // Never echo a fragment of a malformed or oversized object.
    let shown = if text.len() > MAX_PARSE || text.contains(['{', '[', '\\']) || is_secret(text) {
        HIDDEN
    } else {
        text
    };
    let mut preview = Preview {
        text: String::new(),
        limit,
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
            let shown = safe_json(&value, 400);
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
            assert!(!safe_json_text(text, 128).contains("CANARY"));
        }
        assert_eq!(safe_json_text("ordinary text", 128), "ordinary text");
    }

    #[test]
    fn oversized_strings_are_bounded_before_encoding() {
        let value = Value::String("x".repeat(5_000_000));
        let start = std::time::Instant::now();
        let shown = safe_json(&value, 80);
        eprintln!("large JSON preview {:?}", start.elapsed());
        assert!(shown.len() <= 80);
        assert!(safe_json_text(value.as_str().unwrap(), 80).len() <= 80);
    }
}
