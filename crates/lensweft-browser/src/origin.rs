//! Only canonical input goes into browser switches. No URL normalization,
//! resolver lookup or implicit choice of an address during launch.
use super::{Error, Result};
use std::net::{Ipv4Addr, SocketAddr};

#[derive(Clone)]
pub struct Origin {
    scheme: &'static str,
    host: String,
    port: u16,
    address: Ipv4Addr,
}

fn dns_name(host: &str) -> bool {
    host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl Origin {
    // The caller must confirm both the exact HTTPS origin and its IPv4 pin.
    // No live caller. Keep the test harness closed to external destinations.
    pub fn confirmed(value: &str, address: Ipv4Addr) -> Result<Self> {
        let bad = Error::Navigation("invalid origin");
        let (host, port) = value
            .strip_prefix("https://")
            .and_then(|s| s.split_once(':'))
            .ok_or_else(|| bad.clone())?;
        let number = port.parse::<u16>().map_err(|_| bad.clone())?;
        if number == 0
            || number.to_string() != port
            || !dns_name(host)
            || !host
                .rsplit_once('.')
                .is_some_and(|(_, tld)| tld.bytes().all(|b| b.is_ascii_lowercase()))
            || host == "blocked.invalid"
            || host.ends_with(".localhost")
            || host.split('.').any(|label| label.starts_with("xn--"))
            || address.is_loopback()
            || address.is_link_local()
            || address.octets()[0] == 0
            || address.octets()[0] >= 224
        {
            return Err(bad);
        }
        Ok(Self {
            scheme: "https",
            host: host.into(),
            port: number,
            address,
        })
    }

    pub fn fixture(socket: SocketAddr) -> Self {
        assert_eq!(socket.ip(), Ipv4Addr::LOCALHOST);
        assert_ne!(socket.port(), 0);
        Self {
            scheme: "http",
            host: "localhost".into(),
            port: socket.port(),
            address: Ipv4Addr::LOCALHOST,
        }
    }

    pub fn page(&self, index: usize) -> Result<String> {
        let route = ["orders", "next"]
            .get(index)
            .ok_or(Error::Navigation("unknown page"))?;
        let port = match (self.scheme, self.port) {
            ("https", 443) | ("http", 80) => String::new(),
            (_, p) => format!(":{p}"),
        };
        Ok(format!("{}://{}{port}/{route}", self.scheme, self.host))
    }

    pub fn switches(&self) -> String {
        let endpoint = format!("{}:{}", self.host, self.port);
        // Last matching bypass rule wins. First matching MAP wins.
        format!(
            r#"--proxy-server=http://blocked.invalid:80 --proxy-bypass-list="<-loopback>;{}://{endpoint}" --host-resolver-rules="MAP {endpoint} {}, MAP * ^NOTFOUND" --disable-quic --force-webrtc-ip-handling-policy=disable_non_proxied_udp"#,
            self.scheme, self.address
        )
    }
}

// Only canonical network hosts are printable. Drop ambiguous input wholesale.
pub fn refused_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https" | "ws" | "wss") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    if let Some(literal) = host_port.strip_prefix('[') {
        return literal
            .split_once(']')?
            .0
            .parse::<std::net::Ipv6Addr>()
            .ok()
            .map(|ip| ip.to_string());
    }
    let host = host_port.split(':').next()?;
    dns_name(host).then(|| host.to_owned())
}

#[test]
fn canonical_origin_and_pinned_switches() {
    let pin = Ipv4Addr::new(192, 0, 2, 1);
    for bad in [
        "http://site.test:80",
        "https://*.test:443",
        "https://u@site.test:443",
        "https://site.test:443/",
        "https://site.test:443?q",
        "https://site.test:443#x",
        "https://site.test:0",
        "https://site.test:65536",
        "https://site.test:0443",
        "https://site.test",
        "https://127.1:443",
        "https://localhost:443",
        "https://a.localhost:443",
        "https://site.test;other:443",
        "https://site.test\\x:443",
        "https://site.test:443,other",
    ] {
        assert!(Origin::confirmed(bad, pin).is_err());
    }
    assert!(Origin::confirmed("https://site.test:443", Ipv4Addr::LOCALHOST).is_err());
    let origin = Origin::confirmed("https://site.test:443", pin).unwrap();
    assert_eq!(origin.page(0).unwrap(), "https://site.test/orders");
    let args = origin.switches();
    assert!(args.contains(r#"--proxy-bypass-list="<-loopback>;https://site.test:443""#));
    assert!(
        args.contains(r#"--host-resolver-rules="MAP site.test:443 192.0.2.1, MAP * ^NOTFOUND""#)
    );
    for flag in [
        "--disable-quic",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        "--proxy-server=http://blocked.invalid:80",
    ] {
        assert!(args.split_whitespace().any(|arg| arg == flag));
    }
    assert_eq!(
        Origin::fixture("127.0.0.1:1234".parse().unwrap())
            .page(1)
            .unwrap(),
        "http://localhost:1234/next"
    );
}
