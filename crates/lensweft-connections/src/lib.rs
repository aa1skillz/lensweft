//! Connections to services, and the passwords and keys that they need.
//!
//! A connection says to which host a secret may go and how it is sent. The secret
//! itself is kept by the system, under the ID of the connection. A workflow has
//! only that ID, so its file can be given away.
//!
//! Nothing here uses the network.

mod host;
mod secret;
#[cfg(windows)]
mod windows;

pub use host::Host;
pub use secret::{ConnectionStore, MemoryStore, Secret, SecretStore, StoreError, MAX_SECRET_BYTES};
#[cfg(windows)]
pub use windows::WindowsStore;

use zeroize::Zeroizing;

/// The longest ID, and the longest name of a user or a header.
const MAX_NAME_BYTES: usize = 128;

/// Names a connection in a workflow and its secret in the store.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConnectionId(String);

impl ConnectionId {
    /// Lowercase letters, digits and `-`: the store of Windows does not tell
    /// uppercase from lowercase.
    pub fn new(text: &str) -> Option<Self> {
        let sound = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
        let fits = (1..=MAX_NAME_BYTES).contains(&text.len()) && text.bytes().all(sound);
        fits.then(|| Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How the secret is sent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Method {
    /// `Authorization: Bearer <secret>`
    Bearer,
    /// `Authorization: Basic`, with this user and the secret as the password.
    Basic { user: String },
    /// `Authorization: Basic`, with the secret as the user and no password. A key
    /// for a service like this does not belong into `Basic`: the user is no secret.
    BasicKey,
    /// The secret alone, in a header with this name.
    Header { name: String },
}

/// Where a secret may go, and how. It holds no secret.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Connection {
    id: ConnectionId,
    host: Host,
    method: Method,
    // Store metadata only. Never part of a workflow or derived from the secret.
    version: Option<uuid::Uuid>,
}

/// Display metadata for a credential managed by Studio.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedConnection {
    connection: Connection,
    name: String,
}

impl SavedConnection {
    pub fn new(connection: Connection, name: String) -> Option<Self> {
        let name = name.trim();
        (!name.is_empty() && name.len() <= MAX_NAME_BYTES && !has_control(name)).then(|| Self {
            connection,
            name: name.into(),
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Why a secret is not sent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refused {
    /// The address is not one of https with a plain host.
    Address,
    /// The connection is for another host.
    OtherHost,
    /// The secret has a letter that this way of sending does not take.
    Secret,
}

/// A header that carries a secret. It cannot be printed, and is wiped when dropped.
pub struct SecretHeader {
    pub name: String,
    value: Zeroizing<String>,
}

impl SecretHeader {
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl Connection {
    /// None when the name of the user or the header cannot be sent.
    pub fn new(id: ConnectionId, host: Host, method: Method) -> Option<Self> {
        let sound = match &method {
            Method::Bearer | Method::BasicKey => true,
            Method::Basic { user } => {
                user.len() <= MAX_NAME_BYTES && !user.contains(':') && !has_control(user)
            }
            Method::Header { name } => is_own_header(name),
        };
        sound.then_some(Self {
            id,
            host,
            method,
            version: None,
        })
    }

    pub fn versioned(&self) -> bool {
        self.version.is_some()
    }

    fn renewed(&self) -> Self {
        Self {
            version: Some(uuid::Uuid::new_v4()),
            ..self.clone()
        }
    }

    pub fn id(&self) -> &ConnectionId {
        &self.id
    }

    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn method(&self) -> &Method {
        &self.method
    }

    /// What the store keeps beside the secret, so that a connection with this ID
    /// but another host or method never gets it. Nothing in it is secret.
    fn binding(&self) -> String {
        let host = &self.host;
        match &self.method {
            Method::Bearer => format!("{host} bearer"),
            Method::Basic { user } => format!("{host} basic {user}"),
            Method::BasicKey => format!("{host} key"),
            Method::Header { name } => format!("{host} header {}", name.to_ascii_lowercase()),
        }
    }

    #[cfg(any(windows, test))]
    fn stored_binding(&self) -> String {
        format!(
            "@v1:{} {}",
            self.version.expect("versioned write"),
            self.binding()
        )
    }

    #[cfg(any(windows, test))]
    fn from_binding(id: ConnectionId, binding: &str) -> Option<Self> {
        let (version, binding) = match binding.strip_prefix("@v1:") {
            Some(versioned) => {
                let (version, rest) = versioned.split_once(' ')?;
                (Some(uuid::Uuid::try_parse(version).ok()?), rest)
            }
            None => (None, binding),
        };
        let (host, method) = binding.split_once(' ')?;
        let method = match method {
            "bearer" => Method::Bearer,
            "key" => Method::BasicKey,
            _ => match method.split_once(' ')? {
                ("basic", user) => Method::Basic { user: user.into() },
                ("header", name) => Method::Header { name: name.into() },
                _ => return None,
            },
        };
        let mut connection = Connection::new(id, Host::read(host)?, method)?;
        connection.version = version;
        Some(connection)
    }

    /// The header for a request to `address`, which has to be the very host of this
    /// connection. Ask again for the address of a redirect.
    pub fn header(&self, address: &str, secret: &Secret) -> Result<SecretHeader, Refused> {
        if Host::of(address).ok_or(Refused::Address)? != self.host {
            return Err(Refused::OtherHost);
        }
        let secret = secret.reveal();
        let plain = |byte: u8| byte.is_ascii_graphic() || byte == b' ';
        let sendable = match &self.method {
            Method::Basic { .. } => true,
            Method::BasicKey => !secret.contains(':'),
            // Programs do not agree about other letters in a header.
            Method::Bearer | Method::Header { .. } => {
                secret.bytes().all(plain) && secret.trim() == secret
            }
        };
        if !sendable {
            return Err(Refused::Secret);
        }
        let basic = |user: &str, password: &str| {
            let pair = joined(&[user, ":", password]);
            joined(&["Basic ", &base64(pair.as_bytes())])
        };
        let (name, value) = match &self.method {
            Method::Bearer => ("Authorization", joined(&["Bearer ", secret])),
            Method::Basic { user } => ("Authorization", basic(user, secret)),
            Method::BasicKey => ("Authorization", basic(secret, "")),
            Method::Header { name } => (name.as_str(), joined(&[secret])),
        };
        Ok(SecretHeader {
            name: name.into(),
            value,
        })
    }

    /// Replace every credential length, even when this masks ordinary words.
    /// Pass decoded UTF-8 before exposing text to a workflow. Matches literal
    /// and JSON- or URL-escaped text, including mixed escapes for ASCII. Also
    /// matches standard or URL-safe Base64 of the secret and Basic payloads
    /// with or without padding.
    /// JSON nested inside JSON text, HTML escapes, repeated URL escaping and
    /// text decoded with the wrong charset are outside this masking contract.
    pub fn hide(&self, secret: &Secret, answer: Vec<u8>) -> Vec<u8> {
        self.hide_checked(secret, answer, || Ok::<_, std::convert::Infallible>(()))
            .unwrap()
    }

    /// Poll Stop and the caller's deadline during long scans, including
    /// responses with many near matches. Never return a partial result.
    pub fn hide_checked<E>(
        &self,
        secret: &Secret,
        answer: Vec<u8>,
        mut check: impl FnMut() -> Result<(), E>,
    ) -> Result<Vec<u8>, E> {
        let secret = secret.reveal();
        let coded = match &self.method {
            Method::Basic { user } => Some(joined(&[user, ":", secret])),
            Method::BasicKey => Some(joined(&[secret, ":"])),
            Method::Bearer | Method::Header { .. } => None,
        };
        let basic = coded.as_ref().map(|pair| base64(pair.as_bytes()));
        let basic_url = coded.as_ref().map(|pair| base64_url(pair.as_bytes()));
        let encoded = base64(secret.as_bytes());
        let encoded_url = base64_url(secret.as_bytes());
        let mut forms: Vec<&str> = [
            Some(secret),
            Some(encoded.as_str()),
            Some(encoded.trim_end_matches('=')),
            Some(encoded_url.as_str()),
            Some(encoded_url.trim_end_matches('=')),
            basic.as_deref().map(String::as_str),
            basic.as_deref().map(|text| text.trim_end_matches('=')),
            basic_url.as_deref().map(String::as_str),
            basic_url.as_deref().map(|text| text.trim_end_matches('=')),
        ]
        .into_iter()
        .flatten()
        .collect();
        // Where one form is the start of the other, the longer one goes.
        forms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        forms.dedup();
        let found = |rest: &[u8]| {
            forms.iter().find_map(|form| {
                // In plain text a literal backslash can look like a JSON escape.
                length_at(rest, form)
                    .or_else(|| url_length(rest, form))
                    .or_else(|| rest.starts_with(form.as_bytes()).then_some(form.len()))
            })
        };
        let mut hidden = Vec::new();
        let mut copied = 0;
        let mut at = 0;
        let mut next_check = 0;
        while at < answer.len() {
            if at >= next_check {
                check()?;
                next_check = at + 256;
            }
            if let Some(length) = found(&answer[at..]) {
                hidden.extend_from_slice(&answer[copied..at]);
                hidden.extend_from_slice(b"***");
                at += length;
                copied = at;
            } else {
                at += 1;
            }
        }
        if copied == 0 {
            return Ok(answer);
        }
        hidden.extend_from_slice(&answer[copied..]);
        Ok(hidden)
    }
}

/// The bytes that `text` takes at the start of `rest`, when it is there: as it is,
/// or with any of the ways in which JSON can write a letter.
fn length_at(rest: &[u8], text: &str) -> Option<usize> {
    let mut left = rest;
    for letter in text.chars() {
        let (mut plain, mut units) = ([0; 4], [0; 2]);
        let plain = letter.encode_utf8(&mut plain).as_bytes();
        left = if let Some(left) = left.strip_prefix(plain).filter(|_| letter != '\\') {
            left
        } else {
            let escaped = left.strip_prefix(b"\\");
            let short = escaped
                .filter(|_| matches!(letter, '"' | '\\' | '/'))
                .and_then(|left| left.strip_prefix(plain));
            let units = letter.encode_utf16(&mut units);
            let long = || {
                units
                    .iter()
                    .try_fold(left, |left, unit| unit_at(left, *unit))
            };
            // A `\` that nothing escapes is only one outside of JSON.
            short.or_else(long).or_else(|| left.strip_prefix(plain))?
        };
    }
    Some(rest.len() - left.len())
}

/// Percent escapes name UTF-8 bytes. In form data a space can also be '+'.
/// Also recognize ASCII JSON escapes around URL text embedded in JSON.
fn url_length(rest: &[u8], text: &str) -> Option<usize> {
    let mut left = rest;
    for byte in text.bytes() {
        left = match left {
            [b'%', a, b, tail @ ..]
                if char::from(*a).to_digit(16) == Some(u32::from(byte >> 4))
                    && char::from(*b).to_digit(16) == Some(u32::from(byte & 15)) =>
            {
                tail
            }
            [b'+', tail @ ..] if byte == b' ' => tail,
            [first, tail @ ..] if *first == byte => tail,
            [b'\\', b'/', tail @ ..] if byte == b'/' => tail,
            [b'\\', b'u', ..] if byte.is_ascii() => unit_at(left, u16::from(byte))?,
            _ => return None,
        };
    }
    Some(rest.len() - left.len())
}

/// What follows `\u00e9`, when that is this unit.
fn unit_at(rest: &[u8], unit: u16) -> Option<&[u8]> {
    let (digits, left) = rest.strip_prefix(b"\\u")?.split_at_checked(4)?;
    let digit = |byte: &u8| char::from(*byte).to_digit(16);
    let value = digits
        .iter()
        .try_fold(0, |value, byte| Some(value * 16 + digit(byte)?))?;
    (value == u32::from(unit)).then_some(left)
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// Whether it is a name for a header, and not one that belongs to the request.
fn is_own_header(name: &str) -> bool {
    const TAKEN: [&str; 14] = [
        "accept-encoding",
        "connection",
        "content-encoding",
        "content-length",
        "content-type",
        "cookie",
        "expect",
        "host",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
        "via",
    ];
    let letter = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    let lower = name.to_ascii_lowercase();
    (1..=MAX_NAME_BYTES).contains(&name.len())
        && name.bytes().all(letter)
        && !lower.starts_with("proxy-")
        && !TAKEN.contains(&lower.as_str())
}

/// In one piece of memory from the start: growing would leave a copy behind.
fn joined(parts: &[&str]) -> Zeroizing<String> {
    let length = parts.iter().map(|part| part.len()).sum();
    let mut text = Zeroizing::new(String::with_capacity(length));
    parts.iter().for_each(|part| text.push_str(part));
    text
}

fn base64(bytes: &[u8]) -> Zeroizing<String> {
    base64_with(
        bytes,
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/",
    )
}

fn base64_url(bytes: &[u8]) -> Zeroizing<String> {
    base64_with(
        bytes,
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_",
    )
}

fn base64_with(bytes: &[u8], letters: &[u8; 64]) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(3) * 4));
    for three in bytes.chunks(3) {
        let at = |index: usize| u32::from(three.get(index).copied().unwrap_or(0));
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for place in 0..4 {
            let letter = letters[(bits >> (18 - 6 * place) & 63) as usize];
            text.push(if place <= three.len() {
                letter.into()
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_is_as_in_rfc_4648() {
        let pairs = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, coded) in pairs {
            assert_eq!(*base64(plain.as_bytes()), coded);
        }
        assert_eq!(*base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
}
