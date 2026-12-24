use lensweft_connections::Host;

/// The longest address that is sent.
pub const MAX_ADDRESS_BYTES: usize = 8 * 1024;

/// An https address, split in the one way in which it is also sent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Address {
    text: String,
    host: Host,
    /// Where the path starts in `text`.
    path: usize,
    #[cfg(all(test, windows))]
    pub(crate) plain: bool,
}

impl Address {
    /// None unless it is https with a plain host, and only printable ASCII: other
    /// letters have to be written as `%C3%A9` before. What follows `#` is for the
    /// reader and is never sent.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.split('#').next().unwrap_or_default();
        let sound = |byte: u8| byte.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&byte);
        if text.len() > MAX_ADDRESS_BYTES || !text.bytes().all(sound) {
            return None;
        }
        let host = Host::of(text)?;
        let start = "https://".len();
        let path = text[start..].find(['/', '?']);
        // `..` leads to another path than the one that a person reads.
        let folders = text[start..].split('?').next().unwrap_or_default();
        let dots = |part: &str| {
            let part = part.to_ascii_lowercase().replace("%2e", ".");
            part == "." || part == ".."
        };
        if folders.split('/').any(dots) {
            return None;
        }
        Some(Self {
            text: text.into(),
            host,
            path: path.map_or(text.len(), |at| start + at),
            #[cfg(all(test, windows))]
            plain: false,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The path and the query, as they go out.
    pub fn target(&self) -> String {
        match &self.text[self.path..] {
            rest if rest.starts_with('/') => rest.into(),
            rest => format!("/{rest}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_split_as_it_is_sent() {
        for (text, target) in [
            ("https://api.example.com", "/"),
            ("https://api.example.com/", "/"),
            ("https://api.example.com?a=1", "/?a=1"),
            (
                "https://api.example.com/a%20b/?q=a/b?c#part",
                "/a%20b/?q=a/b?c",
            ),
            ("https://a.example/v1..2/...?p=../a", "/v1..2/...?p=../a"),
            ("HTTPS://api.example.com:8443/v1", "/v1"),
        ] {
            let address = Address::read(text).unwrap();
            assert_eq!(address.target(), target, "{text}");
            assert_eq!(Some(address.host()), Host::of(text).as_ref());
            assert!(!address.as_str().contains('#'));
        }
    }

    #[test]
    fn what_could_change_the_request_is_no_address() {
        let long = format!("https://a.example/{}", "a".repeat(MAX_ADDRESS_BYTES));
        for text in [
            "",
            "http://a.example/",
            "https://a.example/a b",
            "https://a.example/\u{e9}",
            "https://a.example/\r\nX: y",
            "https://a.example/\0",
            "https://a.example\\@b.example/",
            "https://a.example/a\\..\\b",
            "https://user@a.example/",
            "https://a.example/v1/../admin",
            "https://a.example/v1/%2E%2e/admin",
            "https://a.example/v1/.",
            &long,
        ] {
            assert!(Address::read(text).is_none(), "{text:?}");
        }
    }
}
