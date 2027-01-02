//! Bounded, display-only previews. Never write these back to the workflow.
use serde_json::Value;

use crate::catalog::Locale;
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

/// Split before lower-to-upper transitions, the last capital in an acronym
/// followed by lowercase, and on both sides of digits and punctuation.
/// Keep accents intact so that “mặt mã” cannot match “mật mã”.
fn words(name: &str) -> Vec<String> {
    let name = icu_normalizer::ComposingNormalizer::new_nfc().normalize(name);
    let mut parts = Vec::new();
    let mut word = String::new();
    let mut chars = name.chars().peekable();
    let mut prev = ' ';
    while let Some(c) = chars.next() {
        if !word.is_empty()
            && (!c.is_alphanumeric()
                || prev.is_numeric() != c.is_numeric()
                || c.is_uppercase()
                    && (prev.is_lowercase()
                        || prev.is_uppercase() && chars.peek().is_some_and(|n| n.is_lowercase())))
        {
            parts.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        prev = c;
    }
    if !word.is_empty() {
        parts.push(word);
    }
    parts
}

pub(in crate::studio) fn is_secret(name: &str) -> bool {
    private_words(&words(name), name.is_ascii())
}

/// Whole credentials and adjacent phrases count, except token usage metrics.
/// Only unaccented names admit the unaccented Vietnamese alternatives.
fn private_words(parts: &[String], ascii: bool) -> bool {
    let count = |s: &String| {
        matches!(
            s.as_str(),
            "total" | "used" | "max" | "prompt" | "completion" | "input" | "output" | "count"
        )
    };
    for (i, word) in parts.iter().enumerate() {
        match word.as_str() {
            "tokens" if (i > 0 && count(&parts[i - 1])) || parts.get(i + 1).is_some_and(count) => {
                continue;
            }
            "password" | "passwd" | "pwd" | "passphrase" | "passcode" | "secret" | "secrets"
            | "token" | "tokens" | "bearer" | "authorization" | "cookie" | "cookies"
            | "credential" | "credentials" | "pin" | "otp" | "apikey" | "privatekey"
            | "accesskey" | "clientsecret" | "secretkey" | "refreshtoken" | "authtoken" => {
                return true;
            }
            "matkhau" | "matma" | "khoabimat" => return true,
            _ => {}
        }
    }
    let joined = parts.concat();
    ["password", "passwd", "apikey", "accesstoken"]
        .iter()
        .any(|key| joined.contains(key))
        || parts
            .windows(2)
            .any(|p| p == ["private", "key"] || p == ["access", "key"])
        || vietnamese(parts, ascii)
}

fn vietnamese(parts: &[String], ascii: bool) -> bool {
    parts.windows(2).any(|p| {
        p == ["mật", "khẩu"]
            || p == ["mật", "mã"]
            || ascii && (p == ["mat", "khau"] || p == ["mat", "ma"])
    }) || parts.windows(3).any(|p| {
        p == ["khoá", "bí", "mật"]
            || p == ["khóa", "bí", "mật"]
            || ascii && p == ["khoa", "bi", "mat"]
    })
}

/// English keys use three words. Vietnamese phrases may need six syllables.
/// An attached version suffix is part of the name, unlike a separate time
/// in a sentence such as "Your token expired at 10:30".
fn private_key(key: &str) -> bool {
    let stem = key.trim_end_matches(|c: char| c.is_ascii_digit());
    let key = if stem.len() < key.len() && !stem.ends_with(char::is_whitespace) {
        stem.strip_suffix(['v', 'V']).unwrap_or(stem)
    } else {
        key
    };
    let parts = words(key);
    let short = &parts[parts.len().saturating_sub(3)..];
    let phrase = &parts[parts.len().saturating_sub(6)..];
    private_words(short, short.iter().all(|s| s.is_ascii()))
        || vietnamese(phrase, phrase.iter().all(|s| s.is_ascii()))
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
            if let Some(after) = tail.strip_prefix(['n', 'r', 't']) {
                next.push('\n');
                rest = after;
            } else if let Some(hex) = tail.strip_prefix('u').and_then(|t| t.get(..4))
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
    // Keep a closing bracket with its key until the assignment is checked.
    // A named header protects its following value.
    let trim = |c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '`');
    let mut named = false;
    for segment in decoded.split(['\n', '\r', '?', '&', ';', ',', '{', '}', '[']) {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let mut fields = segment.split([':', '=']).peekable();
        if !segment.contains([':', '=']) {
            named = false;
            continue;
        }
        while let Some(raw) = fields.next() {
            let Some(value) = fields.peek() else {
                break;
            };
            let key = raw.strip_prefix("- ").unwrap_or(raw).trim_matches(trim);
            if private_key(key) || named && key.eq_ignore_ascii_case("value") {
                return true;
            }
            named = ["name", "key", "header"]
                .iter()
                .any(|n| key.eq_ignore_ascii_case(n))
                && is_secret(value.trim_matches(trim));
        }
    }
    false
}

/// The reader owns a complete result, not a bounded preview. Preserve the
/// original spelling and whitespace whenever no field needs to be hidden.
pub(in crate::studio) fn result_text(text: &str, locale: Locale) -> String {
    fn redact(value: &mut Value, locale: Locale, depth: usize) -> bool {
        let mut changed = false;
        match value {
            Value::Object(fields) => {
                let named = names_secret(fields);
                for (name, field) in fields {
                    if is_secret(name) || (named && name.eq_ignore_ascii_case("value")) {
                        *field = Value::String(hidden(locale).into());
                        changed = true;
                    } else {
                        changed |= redact(field, locale, depth);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    changed |= redact(item, locale, depth);
                }
            }
            Value::String(text) if text.len() <= MAX_PARSE => {
                if depth < 6
                    && text.trim_start().starts_with(['{', '[', '"'])
                    && let Ok(mut inner) = serde_json::from_str::<Value>(text)
                {
                    if redact(&mut inner, locale, depth + 1) {
                        *text = inner.to_string();
                        changed = true;
                    }
                } else if private_assignment(text) {
                    *text = hidden(locale).into();
                    changed = true;
                }
            }
            _ => {}
        }
        changed
    }

    if text.trim_start().starts_with(['{', '[', '"'])
        && let Ok(mut value) = serde_json::from_str::<Value>(text)
    {
        if redact(&mut value, locale, 0) {
            return serde_json::to_string_pretty(&value).expect("JSON value");
        }
    } else if text.len() <= MAX_PARSE && private_assignment(text) {
        return hidden(locale).into();
    }
    text.to_owned()
}

fn names_secret(fields: &serde_json::Map<String, Value>) -> bool {
    fields.iter().any(|(key, v)| {
        ["name", "key", "header"]
            .iter()
            .any(|n| key.eq_ignore_ascii_case(n))
            && v.as_str()
                .is_some_and(|s| s.len() > MAX_PARSE || is_secret(s))
    })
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
                let named_secret = names_secret(fields);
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
    fn full_results_preserve_large_fields_and_only_hide_private_parts() {
        let large = "Plain text with spaces  ".repeat(512);
        assert_eq!(result_text(&large, Locale::En), large);
        let clean = json!({"city":"Hà Nội","story":large});
        let text = serde_json::to_string_pretty(&clean).unwrap();
        assert_eq!(result_text(&text, Locale::Vi), text);
        let mixed = json!({
            "rows":clean,
            "nested":json!({"pwd":"CANARY","order":42}).to_string(),
            "headers":[{"name":"Authorization","value":"CANARY"}],
            "mật khẩu":"CANARY"
        });
        let shown = result_text(&mixed.to_string(), Locale::Vi);
        assert!(!shown.contains("CANARY"));
        assert!(shown.contains("Đã ẩn") && shown.contains("42"));
        assert_eq!(
            serde_json::from_str::<Value>(&shown).unwrap()["rows"],
            clean
        );
    }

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
    fn private_names_and_assignment_text_follow_the_same_word_rule() {
        use Expect::*;
        use Source::*;
        #[derive(Debug, PartialEq)]
        enum Expect {
            Shown,
            Hidden,
        }
        #[derive(Debug)]
        enum Source {
            Name(&'static str),
            Text(&'static str),
        }
        for (input, expected) in [
            (Name("userPwd"), Hidden),
            (Name("tokenValue"), Hidden),
            (Name("secretAnswer"), Hidden),
            (Name("secrets.db"), Hidden),
            (Name("api_tokens"), Hidden),
            (Name("token2"), Hidden),
            (Name("pinCode"), Hidden),
            (Name("otpCode"), Hidden),
            (Name("APIToken"), Hidden),
            (Text("access_token=x"), Hidden),
            (Text("Mật khẩu đăng nhập: x"), Hidden),
            (Text("Mật khẩu truy cập hệ thống: x"), Hidden),
            (Text("Mat khau dang nhap: x"), Hidden),
            (Text("user=Nguyễn matkhau=abc"), Hidden),
            (Text("user[password]=x"), Hidden),
            (Text(r#"config["password"] = "x""#), Hidden),
            (Text("apiKeyV2=x"), Hidden),
            (Text(r"a=1\ntoken=abc"), Hidden),
            (Text(r"C:\new\table.csv"), Shown),
            (Text("host=a user=b password=c"), Hidden),
            (Text("Login: password=abc"), Hidden),
            (Text("10:30 token=abc"), Hidden),
            (Text("Server=x;Uid=y;Pwd=z"), Hidden),
            (Text("Ma\u{323}\u{302}t kha\u{302}\u{309}u: x"), Hidden),
            (Text(r#"HTTP 200 {"access_token":"x"}"#), Hidden),
            (
                Text("[{'name': 'Authorization', 'value': 'Bearer X'}]"),
                Hidden,
            ),
            (Text("- name: Authorization\n  value: Bearer X"), Hidden),
            (Text("Mật khẩu: x"), Hidden),
            (Text("mat khau: x"), Hidden),
            (Text("khoá bí mật: x"), Hidden),
            (Text("khóa bí mật: x"), Hidden),
            (Text("PIN code: 1"), Hidden),
            (
                Text(r#"[{"name":"Authorization","value":"Bearer X"}]"#),
                Hidden,
            ),
            (Text(r#"HTTP 200 {\"access_token\":\"CANARY\"}"#), Hidden),
            (Text(r"p\u0077d=CANARY"), Hidden),
            (Text("Your token expired at 10:30"), Shown),
            (Text("https://erp/reset-password?user=5"), Shown),
            (Text("See the cookie policy at https://a.vn"), Shown),
            (Text("Bề mặt mã SP: A12"), Shown),
            (Text("Password reset\nOrder: 5"), Shown),
            (Name("total_tokens"), Shown),
            (Name("max_tokens"), Shown),
            (Name("tokens used"), Shown),
            (Name("Secretary"), Shown),
            (Name("Author"), Shown),
            (Name("Format match"), Shown),
            (Name("shipping"), Shown),
            (Name("hotpot"), Shown),
            (Text("[URGENT] Order 1001"), Shown),
            (Text(r"C:\Data\a.csv"), Shown),
            (Text("Order 1001: paid"), Shown),
        ] {
            let masked = match input {
                Name(name) => is_secret(name),
                Text(text) => {
                    let display = safe_json_text(text, 512, Locale::En);
                    if expected == Shown {
                        assert_eq!(display, text);
                    }
                    display.contains("Hidden")
                        && !display.contains("Bearer X")
                        && !display.contains("CANARY")
                }
            };
            assert_eq!(if masked { Hidden } else { Shown }, expected, "{input:?}");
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
