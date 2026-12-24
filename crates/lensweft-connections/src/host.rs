use std::fmt;

/// A host and its port, reached with https only.
///
/// The name has to be written plainly: lowercase or uppercase ASCII letters,
/// digits, `-` and `.`. Two programs that read an address in their own way can
/// disagree about anything else (a user before `@`, a `\`, `%2e`, letters of other
/// alphabets), and then a secret would go to a host that nobody meant.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Host {
    name: String,
    port: u16,
}

impl Host {
    /// The host of a whole address, such as `https://api.example.com/v1/orders`.
    pub fn of(address: &str) -> Option<Self> {
        const SCHEME: &str = "https://";
        let scheme = address.get(..SCHEME.len())?;
        if !scheme.eq_ignore_ascii_case(SCHEME) || address.chars().any(|c| c.is_control()) {
            return None;
        }
        let rest = &address[SCHEME.len()..];
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        Self::read(&rest[..end])
    }

    /// Only the host, as it is typed for a connection: `api.example.com` or
    /// `api.example.com:8443`.
    pub fn read(text: &str) -> Option<Self> {
        let (name, port) = match text.split_once(':') {
            None => (text, 443),
            Some((name, port)) => {
                let digits = (1..=5).contains(&port.len())
                    && port.bytes().all(|byte| byte.is_ascii_digit())
                    && !port.starts_with('0');
                (name, port.parse().ok().filter(|_| digits)?)
            }
        };
        let label = |label: &str| {
            let sound = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
            (1..=63).contains(&label.len())
                && label.bytes().all(sound)
                && !label.starts_with('-')
                && !label.ends_with('-')
        };
        if name.len() > 253 || !name.split('.').all(label) || !is_name_or_address(name) {
            return None;
        }
        Some(Self {
            name: name.to_ascii_lowercase(),
            port,
        })
    }
}

impl Host {
    /// In lowercase, without the port.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

/// `127.1`, `2130706433` and `0x7f.1` are other ways to write an address, which
/// not everyone reads alike. A last part like a number needs the usual four.
fn is_name_or_address(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or_default();
    let digits = last.bytes().all(|byte| byte.is_ascii_digit());
    let number = digits || last.starts_with("0x") || last.starts_with("0X");
    !number || name.parse::<std::net::Ipv4Addr>().is_ok()
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)?;
        if self.port != 443 {
            write!(f, ":{}", self.port)?;
        }
        Ok(())
    }
}
