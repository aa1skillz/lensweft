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
    pages: [String; 2],
    denied: TcpListener,
    unexpected: Arc<AtomicUsize>,
    quit: Arc<AtomicBool>,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

impl Site {
    pub fn pages(&self) -> [String; 2] {
        self.pages.clone()
    }

    fn new() -> Self {
        let bind = || {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.set_nonblocking(true).unwrap();
            l
        };
        let listener = bind();
        let denied = bind();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let pages = [format!("{origin}/orders"), format!("{origin}/next")];
        let probe = denied.local_addr().unwrap();
        let quit = Arc::new(AtomicBool::new(false));
        let unexpected = Arc::new(AtomicUsize::new(0));
        let site = Self {
            pages,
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
                let second = match line.as_str() {
                    "GET /orders HTTP/1.1\r\n" => false,
                    "GET /next HTTP/1.1\r\n" => true,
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
                }
                if line != "\r\n" {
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
    fn verify(&self) {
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
    assert!(s.blocked >= 2);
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
