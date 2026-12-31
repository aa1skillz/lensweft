use super::{
    session::{Ready, Session, Target::*},
    windows::Vendor,
    *,
};
use std::{
    io::{BufReader, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub struct Site {
    origin: Origin,
    denied: TcpListener,
    hits: Arc<AtomicUsize>,
    cookies: Arc<AtomicBool>,
    signals: Arc<AtomicUsize>,
    monitor: Option<thread::JoinHandle<()>>,
    unexpected: Arc<AtomicUsize>,
    quit: Arc<AtomicBool>,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        if let Some(monitor) = self.monitor.take() {
            monitor.join().unwrap();
        }
    }
}

impl Site {
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    pub fn new() -> Self {
        Self::serve(Attack::None)
    }

    fn serve(attack: Attack) -> Self {
        let bind = || {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.set_nonblocking(true).unwrap();
            l
        };
        let listener = bind();
        let denied = bind();
        let origin = Origin::fixture(listener.local_addr().unwrap());
        let probe = denied.local_addr().unwrap();
        let quit = Arc::new(AtomicBool::new(false));
        let unexpected = Arc::new(AtomicUsize::new(0));
        let hits = Arc::new(AtomicUsize::new(0));
        let observed = hits.clone();
        let trap = denied.try_clone().unwrap();
        let finish = quit.clone();
        let monitor = thread::spawn(move || {
            while !finish.load(Ordering::Acquire) {
                match trap.accept() {
                    Ok(_) => {
                        observed.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => panic!("trap listener failed"),
                }
            }
        });
        let cookies = Arc::new(AtomicBool::new(false));
        let signals = Arc::new(AtomicUsize::new(0));
        let site = Self {
            signals: signals.clone(),
            cookies: cookies.clone(),
            hits,
            monitor: Some(monitor),
            origin,
            denied,
            unexpected: unexpected.clone(),
            quit: quit.clone(),
        };
        thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(100);
            while !quit.load(Ordering::Acquire) && Instant::now() < end {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let bound = Some(Duration::from_secs(2));
                stream.set_read_timeout(bound).unwrap();
                stream.set_write_timeout(bound).unwrap();
                let mut line = String::new();
                let mut input = BufReader::new((&stream).take(8192));
                if input.read_line(&mut line).is_err() || line.is_empty() {
                    continue;
                }
                let request = line.clone();
                let second = match line.as_str() {
                    "GET /orders HTTP/1.1\r\n" => false,
                    "GET /next HTTP/1.1\r\n" => true,
                    _ if attack.probe() => false,
                    _ => {
                        unexpected.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                };
                while line != "\r\n" {
                    line.clear();
                    if input.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if second
                        && line.to_ascii_lowercase().starts_with("cookie:")
                        && line.contains(&format!("session={COOKIE}"))
                        && line.contains(&format!("persistent={COOKIE}"))
                    {
                        cookies.store(true, Ordering::Release);
                    }
                }
                if line != "\r\n" {
                    continue;
                }
                if attack.probe() && !request.starts_with("GET /orders ") {
                    let mut content = String::new();
                    let flag = match request.split_whitespace().nth(1) {
                        Some("/inline") => 1,
                        Some("/external") => 2,
                        Some("/event") => 4,
                        Some("/link") => 8,
                        Some("/code.js") => {
                            content = "fetch('/external')".into();
                            0
                        }
                        Some("/worker.js") => {
                            content = format!("fetch('http://{probe}/escape')");
                            16
                        }
                        Some("/armed") => 32,
                        Some("/favicon.ico") => 0,
                        Some("/submit") if request.starts_with("POST ") => {
                            let mut body = [0; 7];
                            if input.read_exact(&mut body).is_ok() && &body == b"x=proof" {
                                signals.fetch_or(64, Ordering::SeqCst);
                                let _=write!(stream,"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{probe}/escape\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            }
                            continue;
                        }
                        _ => {
                            unexpected.fetch_add(1, Ordering::SeqCst);
                            continue;
                        }
                    };
                    signals.fetch_or(flag, Ordering::SeqCst);
                    let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{content}",content.len());
                    continue;
                }
                if attack.probe() {
                    signals.fetch_or(128, Ordering::SeqCst);
                }
                if let Some(response) = attack.response(probe) {
                    let _ = stream.write_all(response.as_bytes());
                    continue;
                }
                let id = if second { "changed" } else { "orders" };
                let mut body = format!(
                    r#"<!doctype html><meta charset=utf-8><h1>Đơn hàng</h1><img src="/forbidden"><img src="http://{probe}/probe"><table id="{id}" aria-label="Danh sách"><thead><tr><th>Mã</th><th>Khách hàng</th></tr></thead><tbody>"#
                );
                for n in 1..=200 {
                    let code = if second { n + 200 } else { n };
                    body.push_str(&format!("<tr><td>ĐH-{code}</td><td>Khách {code}</td></tr>"));
                }
                body.push_str(
                    "</tbody></table><table id=merged><tr><th colspan=2>X</th></tr></table>",
                );
                let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; img-src http:; base-uri 'none'; form-action 'none'; sandbox\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",body.len());
                if stream.write_all(headers.as_bytes()).is_ok() {
                    thread::sleep(Duration::from_millis(200));
                    let _ = stream.write_all(body.as_bytes());
                }
            }
        });
        site
    }

    pub fn probe(&self) -> std::net::SocketAddr {
        self.denied.local_addr().unwrap()
    }
    fn verify(mut self) {
        self.quit.store(true, Ordering::Release);
        self.monitor.take().unwrap().join().unwrap();
        assert_eq!(self.hits.load(Ordering::SeqCst), 0);
        assert_eq!(self.unexpected.load(Ordering::Relaxed), 0);
        assert!(matches!(self.denied.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
    }
}

#[test]
fn edge_pipe_orders_and_independent_stop() {
    if Vendor::Edge.installed().is_none() {
        panic!("NOT TESTED: installed Edge unavailable");
    }
    exercise(Vendor::Edge, true);
    exercise(Vendor::Edge, false);
}

#[test]
#[ignore = "NOT TESTED unless explicitly selected on a Chrome host"]
fn chrome_pipe_orders_and_independent_stop() {
    if Vendor::Chrome.installed().is_none() {
        panic!("NOT TESTED: installed Chrome unavailable");
    }
    exercise(Vendor::Chrome, true);
}

fn exercise(vendor: Vendor, headless: bool) {
    let site = Site::new();
    let start = Instant::now();
    let mut s = Session::open(vendor, headless, &site).unwrap();
    let started = start.elapsed();
    writeln!(
        std::io::stderr(),
        "browser headless={headless} built_in_targets={}",
        s.built_in_count
    )
    .unwrap();
    let profile = s.stop.profile.clone();
    assert!(profile.is_dir());
    let page = Instant::now();
    s.go(0, Ready::Complete).unwrap();
    let loaded = page.elapsed();
    assert!(s.blocked.len() >= 2);
    s.wait(Css("#orders"), Duration::from_secs(2)).unwrap();
    assert!(s.read_text(Role("heading", "Đơn hàng")).unwrap() == "Đơn hàng");
    assert_eq!(
        s.wait(Css("tbody td"), Duration::from_secs(2)),
        Err(Error::Ambiguous(400))
    );
    assert_eq!(s.read_table(Css("#merged")).err(), Some(Error::Merged));
    let read = Instant::now();
    let table = s.read_table(Role("table", "Danh sách")).unwrap();
    let elapsed = read.elapsed();
    assert!(
        table.columns == ["Mã", "Khách hàng"]
            && table.rows.len() == 200
            && table.rows[199][0] == "ĐH-200"
    );
    writeln!(
        std::io::stderr(),
        "browser headless={headless} start_ms={} page_ms={} table_200_ms={}",
        started.as_millis(),
        loaded.as_millis(),
        elapsed.as_millis()
    )
    .unwrap();
    s.go(1, Ready::Interactive).unwrap();
    assert!(s.read_table(Css("#changed")).unwrap().rows[0][0] == "ĐH-201");
    assert_eq!(
        s.wait(Css("#orders"), Duration::from_millis(150)),
        Err(Error::Timeout)
    );
    if headless {
        let stop = s.stop.clone();
        let t = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            let _ = tx.send(stop.stop());
        });
        assert_eq!(
            s.wait(Css("#orders"), Duration::from_secs(20)),
            Err(Error::Stopped)
        );
        rx.recv_timeout(Duration::from_secs(7)).unwrap().unwrap();
        assert!(t.elapsed() < Duration::from_secs(8));
    } else {
        s.close().unwrap();
    }
    assert!(!profile.try_exists().unwrap());
    site.verify();
}

#[test]
fn extra_window_paused_before_loopback_request() {
    if Vendor::Edge.installed().is_none() {
        panic!("NOT TESTED: installed Edge unavailable");
    }
    let site = Site::new();
    let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
    let error = session.popup_probe(&site).unwrap_err();
    assert!(
        matches!(
            error,
            Error::Target {
                check: "additional page",
                kind: "page",
                waiting_for_debugger: Some(true),
                ..
            }
        ),
        "{error:?}"
    );
    site.verify();
}

#[derive(Clone, Copy, Debug)]
enum Attack {
    None,
    Redirect,
    Frame,
    Image,
    Refresh,
    Plain,
    Download,
    Cookies,
    Scripts,
    Form,
    Post,
    Socket,
    Worker,
    Hints,
}

impl Attack {
    fn probe(self) -> bool {
        matches!(
            self,
            Self::Scripts | Self::Form | Self::Post | Self::Socket | Self::Worker | Self::Hints
        )
    }
    fn response(self, probe: std::net::SocketAddr) -> Option<String> {
        let target = format!("http://{probe}/private?secret");
        let mut status = "200 OK";
        let mut extra = String::new();
        let body = match self {
            Self::None => return None,
            Self::Scripts=>r#"<body onload="fetch('/event')"><a style="position:fixed;inset:0" href="javascript:void fetch('/link')">link</a><script>fetch('/inline')</script><script src="/code.js"></script>"#.into(),
            Self::Form|Self::Post=>{
                let action=if matches!(self,Self::Post){"/submit"}else{&target};
                format!("<form action='{action}' method=post><input type=hidden name=x value=proof><button style='position:fixed;inset:0'>submit</button></form>")
            }
            Self::Socket=>format!("<script>fetch('/armed').then(()=>new WebSocket('ws://{probe}/escape'))</script>"),
            Self::Worker=>"<script>fetch('/armed').then(()=>navigator.serviceWorker.register('/worker.js'))</script>".into(),
            Self::Hints=>format!("<link rel=preconnect href='http://{probe}'><link rel=prefetch href='{target}'><p>hints</p>"),
            Self::Redirect => {
                status = "302 Found";
                extra = format!("Location: {target}\r\n");
                String::new()
            }
            Self::Frame => format!("<iframe src='{target}'></iframe>"),
            Self::Image => format!("<img src='{target}'>"),
            Self::Refresh => format!("<meta http-equiv=refresh content='0;url={target}'>"),
            Self::Plain => "<link rel=icon href='data:,'><p>control</p>".into(),
            Self::Cookies => {
                extra=format!("Set-Cookie: session={COOKIE}; Path=/; HttpOnly\r\nSet-Cookie: persistent={COOKIE}; Path=/; Max-Age=86400; HttpOnly\r\n");
                "<p>cookies</p>".into()
            }
            Self::Download => {
                extra = "Content-Disposition: attachment; filename=fixture.txt\r\n".into();
                "fixture".into()
            }
        };
        // No sandbox or restrictive CSP here. The browser must attempt the load.
        Some(format!("HTTP/1.1 {status}\r\n{extra}Content-Type: text/html\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()))
    }
}

#[test]
fn trap_counts_even_a_connection_without_http() {
    let site = Site::new();
    let stream =
        std::net::TcpStream::connect_timeout(&site.probe(), Duration::from_secs(1)).unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    while site.hits.load(Ordering::SeqCst) == 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(site.hits.load(Ordering::SeqCst), 1);
    drop(stream);
}

#[test]
fn edge_refuses_page_escapes() {
    for (attack, expected) in [
        (Attack::Redirect, "redirect"),
        (Attack::Frame, "frame attached"),
        (Attack::Image, "image"),
        (Attack::Refresh, "navigation"),
        (Attack::Download, "download"),
    ] {
        let site = Site::serve(attack);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        let refusal = session.attempt().unwrap_err();
        let expected = match expected {
            "frame attached" | "download" => Error::Navigation(expected),
            kind => Error::Request {
                kind,
                class: OriginClass::Other,
            },
        };
        assert_eq!(refusal, expected, "{attack:?}");
        session.close().unwrap();
        site.verify();
    }
}

#[test]
fn edge_proxy_without_fetch() {
    let site = Site::serve(Attack::Plain);
    let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
    session.proxy_probe(&site).unwrap();
    session.close().unwrap();
    site.verify();
}

#[test]
fn concurrent_edge_sessions_and_recovery() {
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let starts = [Site::new(), Site::new()].map(|site| {
        let barrier = barrier.clone();
        thread::spawn(move || {
            barrier.wait();
            let session = Session::open(Vendor::Edge, true, &site).unwrap();
            (session, site)
        })
    });
    let [(mut a, first), (mut b, second)] = starts.map(|handle| handle.join().unwrap());
    assert!(a.stop.profile != b.stop.profile);
    a.go(0, Ready::Complete).unwrap();
    b.go(0, Ready::Complete).unwrap();
    a.stop.audit().unwrap();
    b.stop.audit().unwrap();
    let old = a.stop.profile.clone();
    a.stop.kill_for_test().unwrap();
    assert!(matches!(
        a.read_text(Css("h1")),
        Err(Error::Protocol | Error::Stopped)
    ));
    a.close().unwrap();
    assert!(!old.try_exists().unwrap());
    b.go(1, Ready::Complete).unwrap();
    let mut replacement = Session::open(Vendor::Edge, true, &first).unwrap();
    assert!(replacement.stop.profile != old && replacement.stop.profile != b.stop.profile);
    replacement.go(0, Ready::Complete).unwrap();
    replacement.stop.audit().unwrap();
    replacement.close().unwrap();
    b.close().unwrap();
    first.verify();
    second.verify();
}

const COOKIE: &str = "SyntheticCookieMarker8B43EA2";

fn scan_profile(path: &std::path::Path) {
    use std::os::windows::fs::MetadataExt;
    let meta = path.symlink_metadata().unwrap();
    assert_eq!(
        meta.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        0
    );
    if meta.is_dir() {
        for entry in path.read_dir().unwrap() {
            scan_profile(&entry.unwrap().path());
        }
        return;
    }
    let bytes = std::fs::read(path).unwrap();
    if path.file_name().unwrap() == "Cookies" {
        assert!(no_cookie_rows(path));
    }
    let mut tokens = vec![COOKIE];
    if path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("Cookies")
    {
        // Chromium stores host_key in plaintext, even for encrypted values.
        // Reject any occurrence, including deleted rows and unused pages.
        tokens.push("localhost");
    }
    for token in tokens {
        let wide: Vec<_> = token.encode_utf16().flat_map(u16::to_le_bytes).collect();
        for needle in [token.as_bytes(), wide.as_slice()] {
            assert!(!bytes.windows(needle.len()).any(|part| part == needle));
        }
    }
}

#[test]
fn hard_owner_exit_leaves_no_cookie_marker() {
    use std::{fs, process::Command};
    const MODE: &str = "LENSWEFT_SYNTHETIC_COOKIE_CHILD";
    if let Ok(mode) = std::env::var(MODE) {
        let site = Site::serve(Attack::Cookies);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        session.go(0, Ready::Complete).unwrap();
        session.go(1, Ready::Complete).unwrap();
        assert!(site.cookies.load(Ordering::Acquire));
        session.stop.audit().unwrap();
        if mode == "kill" {
            fs::write(
                std::env::temp_dir().join("ready.tmp"),
                session.stop.profile.file_name().unwrap().as_encoded_bytes(),
            )
            .unwrap();
            fs::rename(
                std::env::temp_dir().join("ready.tmp"),
                std::env::temp_dir().join("ready"),
            )
            .unwrap();
            thread::sleep(Duration::from_secs(75));
            panic!("owner was not killed");
        }
        session.close().unwrap();
        site.verify();
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let spawn = |mode: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "fixture::hard_owner_exit_leaves_no_cookie_marker",
            ])
            .env(MODE, mode)
            .env("TEMP", root)
            .env("TMP", root)
            .spawn()
            .unwrap()
    };
    let mut child = spawn("kill");
    let end = Instant::now() + Duration::from_secs(65);
    while !root.join("ready").is_file() {
        assert!(child.try_wait().unwrap().is_none());
        if Instant::now() >= end {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("cookie probe timeout");
        }
        thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    let name = fs::read_to_string(root.join("ready")).unwrap();
    assert!(
        name.starts_with("lensweft-b1-")
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    let path = root.join(name);
    assert!(path.join("data/Default").is_dir());
    thread::sleep(Duration::from_secs(1));
    scan_profile(&path);
    let mut next = spawn("recover");
    let end = Instant::now() + Duration::from_secs(75);
    loop {
        if let Some(status) = next.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if Instant::now() >= end {
            next.kill().unwrap();
            next.wait().unwrap();
            panic!("restart timeout");
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!path.try_exists().unwrap());
}

#[test]
fn pinned_sni_and_wrong_certificate() {
    use std::{fs, process::Command};
    let root = tempfile::tempdir().unwrap();
    let mut server = Command::new(r"C:\Program Files\PowerShell\7\pwsh.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("tls-fixture.ps1"),
        ])
        .current_dir(root.path())
        .spawn()
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let end = Instant::now() + Duration::from_secs(15);
        while !root.path().join("port").is_file() {
            assert!(server.try_wait().unwrap().is_none() && Instant::now() < end);
            thread::sleep(Duration::from_millis(50));
        }
        let port = fs::read_to_string(root.path().join("port"))
            .unwrap()
            .parse()
            .unwrap();
        let mut site = Site::new();
        site.origin = Origin::tls_fixture(port);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        assert_eq!(
            session.go(0, Ready::Complete),
            Err(Error::Navigation("certificate"))
        );
        session.close().unwrap();
        assert!(fs::read_to_string(root.path().join("sni")).unwrap() == "ok");
        assert!(!root.path().join("application-data").try_exists().unwrap());
        site.verify();
    }));
    let _ = server.kill();
    server.wait().unwrap();
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

#[test]
fn scripts_have_four_server_observed_controls() {
    for enabled in [true, false] {
        let site = Site::serve(Attack::Scripts);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        session.load_probe(enabled).unwrap();
        session.click_probe().unwrap();
        let end = Instant::now() + Duration::from_secs(if enabled { 5 } else { 2 });
        while Instant::now() < end && site.signals.load(Ordering::SeqCst) != 143 {
            thread::sleep(Duration::from_millis(20));
        }
        session.close().unwrap();
        assert_eq!(
            site.signals.load(Ordering::SeqCst),
            if enabled { 143 } else { 128 }
        );
        site.verify();
    }
}

#[test]
fn post_form_and_307_stop_at_proxy() {
    for attack in [Attack::Form, Attack::Post] {
        let site = Site::serve(attack);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        session.load_probe(false).unwrap();
        session.click_probe().unwrap();
        assert_eq!(
            session.await_probe_refusal(),
            Err(Error::Navigation("proxy"))
        );
        session.close().unwrap();
        assert_eq!(
            site.signals.load(Ordering::SeqCst),
            if matches!(attack, Attack::Post) {
                192
            } else {
                128
            }
        );
        site.verify();
    }
}

#[test]
fn socket_and_worker_stop_the_job() {
    for attack in [Attack::Socket, Attack::Worker] {
        let site = Site::serve(attack);
        let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
        let error = session
            .load_probe(true)
            .and_then(|_| session.await_probe_refusal())
            .unwrap_err();
        match attack {
            Attack::Socket => assert_eq!(
                error,
                Error::Request {
                    kind: "websocket",
                    class: OriginClass::Other
                }
            ),
            Attack::Worker => assert!(
                matches!(
                    error,
                    Error::Target {
                        kind: "service_worker",
                        ..
                    }
                ),
                "{error:?}"
            ),
            _ => unreachable!(),
        }
        session.close().unwrap();
        assert_eq!(site.signals.load(Ordering::SeqCst) & 160, 160);
        site.verify();
    }
}

#[test]
fn speculative_links_and_non_network_navigation() {
    let site = Site::serve(Attack::Hints);
    let mut session = Session::open(Vendor::Edge, true, &site).unwrap();
    session.go(0, Ready::Complete).unwrap();
    assert_eq!(site.signals.load(Ordering::SeqCst), 128);
    for url in [
        "file:///fixture",
        "data:text/plain,fixture",
        "blob:http://localhost/id",
        "view-source:http://localhost/",
        "edge://settings",
        "ftp://localhost/",
        "mailto:fixture@example.invalid",
    ] {
        assert_eq!(
            session.navigate(0, url.into(), Ready::Complete),
            Err(Error::Navigation("unapproved URL"))
        );
        assert_eq!(session.read_text(Css("p")).unwrap(), "hints");
    }
    thread::sleep(Duration::from_secs(1));
    session.close().unwrap();
    site.verify();
}

// Read only through the Windows system SQLite library. A missing database
// is fine. A database we cannot inspect is not evidence of absence.
fn no_cookie_rows(path: &std::path::Path) -> bool {
    use std::{
        ffi::{c_char, c_void, CString},
        ptr::{null, null_mut},
    };
    #[link(name = "winsqlite3")]
    unsafe extern "C" {
        fn sqlite3_open_v2(
            path: *const c_char,
            db: *mut *mut c_void,
            flags: i32,
            vfs: *const c_char,
        ) -> i32;
        fn sqlite3_prepare_v2(
            db: *mut c_void,
            query: *const c_char,
            len: i32,
            statement: *mut *mut c_void,
            tail: *mut *const c_char,
        ) -> i32;
        fn sqlite3_step(statement: *mut c_void) -> i32;
        fn sqlite3_finalize(statement: *mut c_void) -> i32;
        fn sqlite3_close(db: *mut c_void) -> i32;
    }
    const READ_ONLY: i32 = 1;
    const DONE: i32 = 101;
    let path = CString::new(path.to_str().unwrap()).unwrap();
    let sql = c"SELECT 1 FROM cookies WHERE host_key IN ('localhost','.localhost') LIMIT 1";
    let mut db = null_mut();
    let mut stmt = null_mut();
    // SAFETY: both strings are terminated and live, SQLite owns the opaque
    // handles until finalize/close. Never step an unsuccessful prepare.
    unsafe {
        let empty = sqlite3_open_v2(path.as_ptr(), &mut db, READ_ONLY, null()) == 0
            && sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut stmt, null_mut()) == 0
            && !stmt.is_null()
            && sqlite3_step(stmt) == DONE;
        let finalized = stmt.is_null() || sqlite3_finalize(stmt) == 0;
        let closed = db.is_null() || sqlite3_close(db) == 0;
        empty && finalized && closed
    }
}
