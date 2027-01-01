use crate::loopback_tls::{provider, Authority, Identity, Server, Socket};
use rustls::{
    server::WebPkiClientVerifier, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::SocketAddr,
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};

pub const CASES: [&str; 13] = [
    "json",
    "csv",
    "missing",
    "error",
    "redirect",
    "login",
    "broken",
    "large",
    "slow",
    "wrong",
    "expired",
    "untrusted",
    "client",
];
const IO_BUDGET: Duration = Duration::from_secs(10);
const JSON: &[u8] = br#"{"count":2}"#;
const CSV: &[u8] = b"id,name\n1,caf\xe9";
const LARGE: usize = (16 << 20) + 1;

pub struct WebTls {
    server: Server,
    pub waiting: mpsc::Receiver<Instant>,
    pub done: mpsc::Receiver<io::Result<()>>,
}

impl WebTls {
    pub fn start(case: &'static str, ca: &Authority) -> Self {
        let identity = match case {
            "wrong" => ca.server("wrong.example", false),
            "expired" => ca.server("127.0.0.1", true),
            "untrusted" => Identity::self_signed("127.0.0.1"),
            _ => ca.server("127.0.0.1", false),
        };
        let builder = ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap();
        let builder = if case == "client" {
            let mut roots = RootCertStore::empty();
            roots.add(ca.cert.clone()).unwrap();
            builder.with_client_cert_verifier(
                WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider())
                    .build()
                    .unwrap(),
            )
        } else {
            builder.with_no_client_auth()
        };
        let config = Arc::new(
            builder
                .with_single_cert(vec![identity.cert], identity.key)
                .unwrap(),
        );
        let (waiting_tx, waiting) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let server = Server::start(IO_BUDGET, move |listener| {
            let result = listener
                .accept(IO_BUDGET)
                .and_then(|socket| serve(case, socket, config, waiting_tx));
            let _ = done_tx.send(result);
        });
        Self {
            server,
            waiting,
            done,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.server.address
    }
}

fn serve(
    case: &str,
    mut socket: Socket,
    config: Arc<ServerConfig>,
    waiting: mpsc::Sender<Instant>,
) -> io::Result<()> {
    let mut conn = ServerConnection::new(config).unwrap();
    let rejecting = matches!(case, "wrong" | "expired" | "untrusted" | "client");
    if let Err(error) = conn.complete_io(&mut socket) {
        return if rejecting && (error.kind() == io::ErrorKind::InvalidData || peer_closed(&error)) {
            Ok(())
        } else {
            Err(error)
        };
    }
    let mut tls = StreamOwned::new(conn, socket);
    if rejecting {
        // A client can validate the peer after finishing the handshake.
        return match tls.read(&mut [0]) {
            Ok(0) => Ok(()),
            Err(error) if peer_closed(&error) => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::other("request after negative TLS control")),
        };
    }
    read_get(case, &mut tls)?;
    if case == "slow" {
        waiting.send(Instant::now()).map_err(io::Error::other)?;
        thread::sleep(Duration::from_secs(2));
    }

    let result = answer(case, &mut tls);
    if matches!(case, "slow" | "large") && result.as_ref().is_err_and(peer_closed) {
        // WinHTTP can close as soon as Stop or the size limit takes effect.
        return Ok(());
    }
    result
}

fn peer_closed(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
    )
}

fn read_get(case: &str, stream: &mut impl Read) -> io::Result<()> {
    let mut reader = BufReader::new(stream.take(16 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line != format!("GET /{case} HTTP/1.1\r\n") {
        return Err(io::Error::other("unexpected fixture request"));
    }
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line == "\r\n" {
            return Ok(());
        }
        if line.split_once(':').is_some_and(|(name, _)| {
            ["Cookie", "Authorization", "Proxy-Authorization"]
                .iter()
                .any(|header| name.eq_ignore_ascii_case(header))
        }) {
            return Err(io::Error::other("unexpected fixture credentials"));
        }
    }
}

fn answer(case: &str, tls: &mut StreamOwned<ServerConnection, Socket>) -> io::Result<()> {
    let status = match case {
        "missing" => "404 Not Found",
        "error" => "500 Server Error",
        "redirect" => "302 Found\r\nLocation: /other\r\nSet-Cookie: demo=1",
        "login" => "401 Unauthorized\r\nWWW-Authenticate: Negotiate",
        _ => "200 OK",
    };
    let (kind, body) = if case == "csv" {
        ("text/csv; charset=windows-1252", CSV)
    } else {
        ("application/json", JSON)
    };
    let length = match case {
        "large" => LARGE,
        "broken" => body.len() + 1,
        _ => body.len(),
    };
    write!(
        tls,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    if case == "large" {
        io::copy(&mut io::repeat(0).take(length as u64), tls)?;
    } else {
        tls.write_all(body)?;
    }
    tls.conn.send_close_notify();
    tls.flush()
}

#[test]
fn rustls_client_observes_all_web_tls_cases() {
    use rustls::{AlertDescription, CertificateError, ClientConfig, ClientConnection, Error};
    use std::net::TcpStream;

    let started = Instant::now();
    let ca = Authority::new();
    let mut roots = RootCertStore::empty();
    roots.add(ca.cert.clone()).unwrap();
    let config = Arc::new(
        ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );

    for case in CASES {
        let fixture = WebTls::start(case, &ca);
        let mut socket = TcpStream::connect_timeout(&fixture.address(), IO_BUDGET).unwrap();
        socket.set_read_timeout(Some(IO_BUDGET)).unwrap();
        socket.set_write_timeout(Some(IO_BUDGET)).unwrap();
        let mut conn =
            ClientConnection::new(config.clone(), "127.0.0.1".try_into().unwrap()).unwrap();
        match case {
            "wrong" | "expired" | "untrusted" | "client" => {
                let error = conn.complete_io(&mut socket).expect_err(case);
                let tls_error = error.get_ref().and_then(|err| err.downcast_ref::<Error>());
                assert!(
                    match case {
                        "wrong" => matches!(
                            tls_error,
                            Some(Error::InvalidCertificate(
                                CertificateError::NotValidForName
                                    | CertificateError::NotValidForNameContext { .. },
                            ))
                        ),
                        "expired" => matches!(
                            tls_error,
                            Some(Error::InvalidCertificate(
                                CertificateError::Expired | CertificateError::ExpiredContext { .. },
                            ))
                        ),
                        "untrusted" => matches!(
                            tls_error,
                            Some(Error::InvalidCertificate(CertificateError::UnknownIssuer))
                        ),
                        "client" =>
                            tls_error
                                == Some(&Error::AlertReceived(
                                    AlertDescription::CertificateRequired
                                )),
                        _ => unreachable!(),
                    },
                    "{case}: {error:?}"
                );
            }
            _ => {
                let mut tls = StreamOwned::new(conn, socket);
                write!(tls, "GET /{case} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
                tls.flush().unwrap();
                let wait_started = if case == "slow" {
                    Some(fixture.waiting.recv_timeout(IO_BUDGET).unwrap())
                } else {
                    None
                };
                let mut reader = BufReader::new(tls);
                let mut headers = String::new();
                loop {
                    assert_ne!(reader.read_line(&mut headers).unwrap(), 0, "{case}");
                    if headers.ends_with("\r\n\r\n") {
                        break;
                    }
                }
                let mut body = Vec::new();
                reader.read_to_end(&mut body).unwrap();
                if let Some(wait_started) = wait_started {
                    assert!(wait_started.elapsed() >= Duration::from_secs(1));
                }
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("Content-Length: ")
                            .map(|s| s.parse::<usize>().unwrap())
                    })
                    .unwrap();
                match case {
                    "csv" => {
                        assert!(
                            headers.contains("Content-Type: text/csv; charset=windows-1252\r\n")
                        );
                        assert_eq!(body, CSV);
                    }
                    "missing" => assert!(headers.starts_with("HTTP/1.1 404 ")),
                    "error" => assert!(headers.starts_with("HTTP/1.1 500 ")),
                    "redirect" => assert!(headers.starts_with(
                        "HTTP/1.1 302 Found\r\nLocation: /other\r\nSet-Cookie: demo=1\r\n"
                    )),
                    "login" => assert!(headers.starts_with(
                        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Negotiate\r\n"
                    )),
                    "broken" => assert_eq!(length, body.len() + 1),
                    "large" => {
                        assert_eq!(body.len(), LARGE);
                        assert!(body.iter().all(|byte| *byte == 0));
                    }
                    _ => {
                        assert!(headers.starts_with("HTTP/1.1 200 "));
                        assert_eq!(body, JSON);
                    }
                }
                if case != "broken" {
                    assert_eq!(length, body.len(), "{case}");
                }
            }
        }
        fixture.done.recv_timeout(IO_BUDGET).unwrap().unwrap();
    }
    eprintln!("rustls web fixture (13 cases): {:?}", started.elapsed());
}
