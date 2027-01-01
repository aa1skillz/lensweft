use crate::loopback_tls::{provider, Identity, Server, Socket};
use rustls::{
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
    ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

pub const HOST: &str = "pinned.test";
const CONNECTION_BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug)]
struct Resolver {
    key: Arc<CertifiedKey>,
    sni: AtomicU8,
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let pinned = hello.server_name() == Some(HOST);
        self.sni
            .fetch_or(if pinned { 1 } else { 2 }, Ordering::Relaxed);
        pinned.then(|| self.key.clone())
    }
}

pub struct BrowserTls {
    server: Server,
    resolver: Arc<Resolver>,
    application_data: Arc<AtomicBool>,
    rejected: mpsc::Receiver<()>,
}

impl BrowserTls {
    pub fn start(identity: Identity, backend: Option<SocketAddr>) -> Self {
        let provider = provider();
        let key = CertifiedKey::from_der(vec![identity.cert], identity.key, &provider).unwrap();
        let resolver = Arc::new(Resolver {
            key: Arc::new(key),
            sni: AtomicU8::new(0),
        });
        let config = Arc::new(
            ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(resolver.clone()),
        );
        let application_data = Arc::new(AtomicBool::new(false));
        let observed = application_data.clone();
        let (rejected_tx, rejected) = mpsc::channel();
        let server = Server::start(Duration::from_secs(65), move |listener| {
            thread::scope(|scope| {
                let mut workers: Vec<thread::ScopedJoinHandle<'_, ()>> = Vec::new();
                while let Ok(socket) = listener.accept(CONNECTION_BUDGET) {
                    workers.retain(|worker| !worker.is_finished());
                    assert!(workers.len() < 16, "too many browser TLS connections");
                    let config = config.clone();
                    let observed = &observed;
                    let rejected = &rejected_tx;
                    workers.push(scope.spawn(move || {
                        let mut tls =
                            StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
                        if let Some(backend) = backend {
                            // An idle, rejected or cancelled browser connection can close at any time.
                            // The test checks the actual replies and the order fixture's request counts.
                            let _ = forward(&mut tls, backend);
                        } else {
                            let closed = match tls.read(&mut [0]) {
                                Ok(0) => true,
                                Ok(_) => {
                                    observed.store(true, Ordering::Release);
                                    false
                                }
                                Err(error) => matches!(
                                    error.kind(),
                                    io::ErrorKind::InvalidData
                                        | io::ErrorKind::UnexpectedEof
                                        | io::ErrorKind::ConnectionReset
                                        | io::ErrorKind::ConnectionAborted
                                        | io::ErrorKind::BrokenPipe
                                ),
                            };
                            if closed && tls.conn.server_name() == Some(HOST) {
                                let _ = rejected.send(());
                            }
                        }
                    }));
                }
            });
        });
        Self {
            server,
            resolver,
            application_data,
            rejected,
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.server.address
    }

    pub fn verify(self, expect_no_data: bool) {
        if expect_no_data {
            self.rejected
                .recv_timeout(Duration::from_secs(2))
                .expect("pinned client did not close the wrong-certificate connection");
        }
        drop(self.server);
        assert_eq!(
            self.resolver.sni.load(Ordering::Acquire),
            1,
            "TLS fixture expected exactly the pinned SNI"
        );
        if expect_no_data {
            assert!(!self.application_data.load(Ordering::Acquire));
        }
    }
}

fn forward(tls: &mut StreamOwned<ServerConnection, Socket>, backend: SocketAddr) -> io::Result<()> {
    const HEADER_LIMIT: u64 = 16 * 1024;
    const BODY_LIMIT: usize = 8192;
    let mut head = Vec::new();
    let mut length = 0;
    let budget = tls.sock.budget.clone();
    let mut request = BufReader::new(Read::by_ref(tls).take(HEADER_LIMIT + BODY_LIMIT as u64));
    loop {
        let start = head.len();
        if request.read_until(b'\n', &mut head)? == 0 || head.len() as u64 > HEADER_LIMIT {
            return Err(io::Error::other("incomplete order fixture request headers"));
        }
        let line = &head[start..];
        if line == b"\r\n" {
            break;
        }
        let content_length = std::str::from_utf8(line)
            .ok()
            .and_then(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("Content-Length"));
        if let Some((_, value)) = content_length {
            length = value.trim().parse::<usize>().map_err(io::Error::other)?;
        }
    }
    if length > BODY_LIMIT {
        return Err(io::Error::other("order fixture request body too large"));
    }
    let start = head.len();
    head.resize(start + length, 0);
    request.read_exact(&mut head[start..])?;

    // The existing order fixture closes after one response in both trusted modes.
    let mut plain = budget.socket(TcpStream::connect_timeout(
        &backend,
        Duration::from_secs(1),
    )?)?;
    plain.write_all(&head)?;
    io::copy(&mut plain, tls)?;
    tls.conn.send_close_notify();
    tls.flush()
}

#[test]
fn browser_tls_records_sni_and_forwards_orders() {
    use crate::loopback_tls::Authority;
    use rustls::{CertificateError, ClientConfig, ClientConnection, Error, RootCertStore};

    let ca = Authority::new();
    let mut roots = RootCertStore::empty();
    roots.add(ca.cert.clone()).unwrap();
    let config = Arc::new(
        ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let connect = |fixture: &BrowserTls| {
        let socket = TcpStream::connect_timeout(&fixture.address(), CONNECTION_BUDGET).unwrap();
        socket.set_read_timeout(Some(CONNECTION_BUDGET)).unwrap();
        socket.set_write_timeout(Some(CONNECTION_BUDGET)).unwrap();
        StreamOwned::new(
            ClientConnection::new(config.clone(), HOST.try_into().unwrap()).unwrap(),
            socket,
        )
    };

    let wrong = BrowserTls::start(Identity::self_signed("wrong.test"), None);
    let mut tls = connect(&wrong);
    let error = tls.conn.complete_io(&mut tls.sock).unwrap_err();
    assert_eq!(
        error
            .get_ref()
            .and_then(|error| error.downcast_ref::<Error>()),
        Some(&Error::InvalidCertificate(CertificateError::UnknownIssuer)),
    );
    drop(tls);
    wrong.verify(true);

    const REQUEST: &[u8] = b"POST /order HTTP/1.1\r\nHost: pinned.test\r\nCookie: session=ok\r\nContent-Length: 4\r\n\r\nitem";
    const RESPONSE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
    let backend = Server::start(CONNECTION_BUDGET, |listener| {
        let mut socket = listener.accept(CONNECTION_BUDGET).unwrap();
        let mut request = vec![0; REQUEST.len()];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(request, REQUEST);
        socket.write_all(RESPONSE).unwrap();
    });
    let trusted = BrowserTls::start(ca.server(HOST, false), Some(backend.address));
    let mut tls = connect(&trusted);
    tls.write_all(REQUEST).unwrap();
    tls.flush().unwrap();
    let mut response = Vec::new();
    tls.read_to_end(&mut response).unwrap();
    assert_eq!(response, RESPONSE);
    trusted.verify(false);
}
