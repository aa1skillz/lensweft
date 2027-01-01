//! Shared by the Browser and Runtime test targets.
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
#[path = "windows_test_root.rs"]
pub mod windows;

#[expect(
    deprecated,
    reason = "ring is sufficient for these loopback TLS 1.2 and 1.3 tests"
)]
pub fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

pub struct Authority {
    pub cert: CertificateDer<'static>,
    issuer: Issuer<'static, KeyPair>,
}

fn certificate_params(name: &str, names: Vec<String>, expired: bool) -> CertificateParams {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = rcgen::date_time_ymd(1970, 1, 1) + since_epoch;
    let mut params = CertificateParams::new(names).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params.not_before = now - Duration::from_secs(3600);
    params.not_after = if expired {
        now - Duration::from_secs(300)
    } else {
        now + Duration::from_secs(900)
    };
    params
}

impl Authority {
    pub fn new() -> Self {
        let key = KeyPair::generate().unwrap();
        // Distinct subjects keep parallel machine-store trust fixtures independent.
        let public_key = key.public_key_raw();
        let suffix: String = public_key[public_key.len() - 16..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut params =
            certificate_params(&format!("Lensweft TLS fixture {suffix}"), vec![], false);
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        params.not_after += Duration::from_secs(60);
        let cert = params.self_signed(&key).unwrap().der().clone();
        let issuer = Issuer::new(params, key);
        Self { cert, issuer }
    }

    pub fn server(&self, name: &str, expired: bool) -> Identity {
        Identity::new(name, expired, Some(&self.issuer))
    }
}

impl Identity {
    pub fn self_signed(name: &str) -> Self {
        Self::new(name, false, None)
    }

    fn new(name: &str, expired: bool, issuer: Option<&Issuer<'_, KeyPair>>) -> Self {
        let mut params = certificate_params(name, vec![name.into()], expired);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        let key = KeyPair::generate().unwrap();
        let cert = match issuer {
            Some(issuer) => params.signed_by(&key, issuer),
            None => params.self_signed(&key),
        }
        .unwrap();
        Self {
            cert: cert.der().clone(),
            key: PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        }
    }
}

const POLL: Duration = Duration::from_millis(2);

#[derive(Clone)]
pub struct Budget {
    end: Instant,
    stop: Arc<AtomicBool>,
}

impl Budget {
    fn remaining(&self) -> io::Result<Duration> {
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::from(io::ErrorKind::ConnectionAborted));
        }
        self.end
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }

    fn poll<T>(&self, mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        loop {
            let left = self.remaining()?;
            match op() {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(POLL.min(left));
                }
                result => return result,
            }
        }
    }

    pub fn socket(&self, stream: TcpStream) -> io::Result<Socket> {
        stream.set_nonblocking(true)?;
        Ok(Socket {
            stream,
            budget: self.clone(),
        })
    }
}

pub struct Socket {
    stream: TcpStream,
    pub budget: Budget,
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.budget.poll(|| self.stream.read(buffer))
    }
}

impl Write for Socket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.budget.poll(|| self.stream.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.budget.remaining().map(|_| ())
    }
}

pub struct Listener {
    listener: TcpListener,
    budget: Budget,
}

impl Listener {
    pub fn accept(&self, timeout: Duration) -> io::Result<Socket> {
        let (stream, _) = self.budget.poll(|| self.listener.accept())?;
        let connection = Budget {
            end: Instant::now() + timeout,
            stop: self.budget.stop.clone(),
        };
        connection.socket(stream)
    }
}

pub struct Server {
    pub address: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(lifetime: Duration, serve: impl FnOnce(Listener) + Send + 'static) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let budget = Budget {
            end: Instant::now() + lifetime,
            stop: stop.clone(),
        };
        // bind() starts listening before the test receives the address.
        let worker = thread::spawn(move || serve(Listener { listener, budget }));
        Self {
            address,
            stop,
            worker: Some(worker),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        match self.worker.take().unwrap().join() {
            Err(error) if !thread::panicking() => std::panic::resume_unwind(error),
            _ => {}
        }
    }
}
