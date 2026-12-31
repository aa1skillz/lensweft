use super::*;
use crate::session::{actions::*, Target};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    Slow,
    Redirect,
    Expired,
    Foreign,
    Retry408,
    RetryClose,
    External,
    Meta,
    Header,
    Unauthorized,
    Chain,
    Empty,
    LoginSwap,
    ReadPolicy,
}

#[derive(Default)]
struct Counts {
    login: AtomicUsize,
    order: AtomicUsize,
    edit: AtomicUsize,
    modify: AtomicUsize,
    cancel: AtomicUsize,
    other: AtomicUsize,
    allowed_reads: AtomicUsize,
    reused: AtomicBool,
    marked: AtomicBool,
}
fn parent(name: &str) -> bool {
    crate::windows::watchdog::checked_parent(name, &[CANARY, PASSWORD, MARK])
}

const MARK: &str = "probe472";
const CANARY: &str = "privatePage683";
const PASSWORD: &str = "opaquePass583";

fn shop(mode: Mode) -> (Site, Arc<Counts>) {
    let mut site = Site::new();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    site.origin = Origin::fixture(server.local_addr().unwrap());
    server.set_nonblocking(true).unwrap();
    let counts = Arc::<Counts>::default();
    let n = counts.clone();
    let quit = site.quit.clone();
    thread::spawn(move || {
        let mut signed = false;
        let mut token = None;
        let mut generation = 0_u64;
        let mut saved = false;
        let mut keep = None;
        while !quit.load(Ordering::Acquire) {
            let reused = keep.is_some();
            let mut stream = if let Some(stream) = keep.take() {
                stream
            } else {
                let Ok((stream, _)) = server.accept() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };
                stream
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new((&stream).take(16384));
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut len = 0;
            let mut cookie = false;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length: ") {
                    len = v.trim().parse::<usize>().unwrap_or(0);
                }
                cookie |= h.contains("session=ok");
            }
            if len > 8192 {
                continue;
            }
            let mut bytes = vec![0; len];
            if reader.read_exact(&mut bytes).is_err() {
                continue;
            }
            let mut status = "200 OK";
            let mut headers = "";
            let login = |nonce: u64| {
                if mode == Mode::LoginSwap {
                    return format!(
                        r#"<style>body:not(:has(input:placeholder-shown)) #login {{ display: none }}</style>
                        <a id=replacement href="/next">Continue</a>
                        <form method=post action="/login"><input name=u><input name=p type=password placeholder="Password"><input type=hidden name=t value={nonce}><button id=login>Sign in</button></form>"#
                    );
                }
                format!(
                    r#"<div>{CANARY}</div><form method=post action="/login"><input name=u><input name=p type=password><input type=hidden name=t value={nonce}><button id=login>Sign in</button></form>"#
                )
            };
            let keep_alive =
                matches!(mode, Mode::Retry408 | Mode::RetryClose) && line.starts_with("GET /edit?");
            let html = match line.trim_end() {
                "GET /orders HTTP/1.1" => {
                    generation += 1;
                    token = Some(generation);
                    login(generation)
                }
                "POST /login HTTP/1.1" => {
                    n.login.fetch_add(1, Ordering::SeqCst);
                    signed = token.take().is_some_and(|nonce| {
                        bytes == format!("u=reader&p={PASSWORD}&t={nonce}").as_bytes()
                    });
                    if signed {
                        headers = "Set-Cookie: session=ok; HttpOnly; SameSite=Strict\r\n";
                    }
                    "<p>Answer</p>".into()
                }
                "GET /next HTTP/1.1" if signed && cookie => {
                    let rows = (1..=20)
                        .map(|i| {
                            format!(r#"<tr><td><form method=get action="/order?id={i}"><button id="row{i}" name=id value="{i}">{i}</button></form></td></tr>"#)
                        })
                        .collect::<String>();
                    let extra = if mode == Mode::ReadPolicy {
                        r#"<form action="/order"><input type=hidden name=action value=edit><button id=read name=id value=7>Read</button></form>
                        <form action="/order?old=1"><input type=hidden name=action value=edit><button id=replace name=id value=7>Read</button></form>
                        <form action="/order"><input type=hidden name=_Charset_ value=utf-8><button id=charset name=id value=7>Read</button></form>
                        <a id=denied href="/order?action=delete&amp;id=7">Denied</a>
                        <a id=redirect href="/read-redirect">Redirect</a>
                        <a id=redirect-denied href="/read-redirect-denied">Redirect denied</a>"#
                    } else {
                        ""
                    };
                    format!("<table><tr><th>Order</th></tr>{rows}</table><input id=outside name=outside>{extra}")
                }
                "GET /next HTTP/1.1" => format!("<p id=refused>Refused</p>{}", login(0)),
                "GET /read-redirect HTTP/1.1" if signed && cookie => {
                    status = "302 Found";
                    headers = "Location: /order?action=edit&id=7\r\n";
                    String::new()
                }
                "GET /read-redirect-denied HTTP/1.1" if signed && cookie => {
                    status = "302 Found";
                    headers = "Location: /order?action=delete&id=7\r\n";
                    String::new()
                }
                "GET /order?action=edit&id=7 HTTP/1.1" if signed && cookie => {
                    n.allowed_reads.fetch_add(1, Ordering::SeqCst);
                    "<p>Read answer</p>".into()
                }
                "GET /order?id=7 HTTP/1.1" if signed && cookie => {
                    n.order.fetch_add(1, Ordering::SeqCst);
                    if mode == Mode::Chain && saved {
                        status = "302 Found";
                        headers = "Location: /order?id=7\r\n";
                    }
                    format!(
                        r#"<p id=note>{}</p><a id=edit href="/edit?t=42">Note</a>"#,
                        if saved { MARK } else { "" }
                    )
                }
                "GET /edit?t=42 HTTP/1.1" if !signed && mode == Mode::Expired => {
                    n.edit.fetch_add(1, Ordering::SeqCst);
                    login(0)
                }
                "GET /edit?t=42 HTTP/1.1" if signed && cookie => {
                    n.edit.fetch_add(1, Ordering::SeqCst);
                    if mode == Mode::Expired {
                        signed = false;
                        login(0)
                    } else {
                        let path = if mode == Mode::Foreign {
                            "https://elsewhere.test/write"
                        } else {
                            "/write?t=42"
                        };
                        let extra = if mode == Mode::External {
                            r#"<input form=noteform name=outside value=x>"#
                        } else {
                            ""
                        };
                        format!(
                            r#"{extra}<form id=noteform action="{path}" method=post><input type=hidden name=token value=42><textarea name=note>old</textarea><select name=kind><option value=a>A</option><option value=b>B</option></select><button name=cancel value=yes>Cancel</button><button name=modify value=yes>Modify</button></form><input hidden><input disabled><input readonly><input style="visibility:hidden" id=invisible><input maxlength=2 id=short>"#
                        )
                    }
                }
                "POST /write?t=42 HTTP/1.1" if signed && cookie => {
                    if bytes.ends_with(b"cancel=yes") {
                        n.cancel.fetch_add(1, Ordering::SeqCst);
                    } else {
                        n.modify.fetch_add(1, Ordering::SeqCst);
                    }
                    saved = bytes == format!("token=42&note={MARK}&kind=b&modify=yes").as_bytes();
                    n.marked.store(saved, Ordering::SeqCst);
                    if matches!(mode, Mode::Retry408 | Mode::RetryClose)
                        && n.modify.load(Ordering::SeqCst) == 1
                    {
                        n.reused.store(reused, Ordering::SeqCst);
                        if mode == Mode::Retry408 {
                            let _=stream.write_all(b"HTTP/1.1 408 Request Timeout\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        }
                        continue;
                    }
                    if mode == Mode::Slow {
                        thread::sleep(Duration::from_secs(4));
                    }
                    status = if mode == Mode::Redirect {
                        "307 Temporary Redirect"
                    } else {
                        "303 See Other"
                    };
                    match mode {
                        Mode::Meta => {
                            status = "200 OK";
                            r#"<meta http-equiv=refresh content="1;url=/unexpected">"#.into()
                        }
                        Mode::Header => {
                            status = "200 OK";
                            headers = "Refresh: 1;url=/unexpected\r\n";
                            String::new()
                        }
                        Mode::Unauthorized => {
                            status = "401 Unauthorized";
                            String::new()
                        }
                        Mode::Empty => {
                            status = "204 No Content";
                            String::new()
                        }
                        _ => {
                            headers = "Location: /order?id=7\r\n";
                            String::new()
                        }
                    }
                }
                _ => {
                    n.other.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
            };
            // Keep unrelated favicon loads out of the interval between the
            // form answer and the independent GET.
            let html = if status == "200 OK" {
                format!(r#"<link rel="icon" href="data:,">{html}"#)
            } else {
                html
            };
            let connection = if keep_alive { "keep-alive" } else { "close" };
            let _=write!(stream,"HTTP/1.1 {status}\r\n{headers}Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n{html}",html.len());
            if keep_alive {
                keep = Some(stream)
            }
        }
    });
    (site, counts)
}

fn login(s: &mut Session, password: &str) -> Login {
    s.go(0, Ready::Complete).unwrap();
    s.sign_in(
        (Css("[name=u]"), "reader"),
        Css("[name=p]"),
        Css("#login"),
        Secret::new(password.as_bytes().to_vec()),
        (1, Css("table"), Css("#refused")),
        || Ok(()),
    )
}
fn check(page: usize, target: Target) -> Check {
    Check {
        page,
        target,
        follow: &[],
        expected: None,
    }
}
fn open_order(s: &mut Session) {
    assert_eq!(login(s, PASSWORD), Login::SignedIn);
    assert_eq!(s.read_table(Css("table")).unwrap().rows.len(), 20);
    assert_eq!(
        s.press(
            Css("#row7"),
            || Ok(()),
            Check {
                follow: &[("/order", &[("id", QueryValue::Exact("7"))])],
                ..check(2, Css("#note"))
            },
            Duration::from_secs(10)
        ),
        Effect::Done
    );
}
fn edit(s: &mut Session, expired: bool) {
    assert_eq!(
        s.press(
            Css("#edit"),
            || Ok(()),
            Check {
                follow: &[("/edit", &[("t", QueryValue::Exact("42"))])],
                ..check(
                    3,
                    if expired {
                        Css("#login")
                    } else {
                        Css("textarea")
                    }
                )
            },
            Duration::from_secs(10)
        ),
        Effect::Done
    );
}
fn fill(s: &mut Session) {
    s.fill(Css("textarea"), MARK).unwrap();
    s.choose(Css("select"), "b").unwrap();
}
fn note_check() -> Check<'static> {
    Check {
        page: 2,
        target: Css("#note"),
        follow: &[("/order", &[("id", QueryValue::Exact("7"))])],
        expected: Some(MARK),
    }
}
fn save(s: &mut Session, timeout: u64) -> Effect {
    s.press_set(
        Css("[name=modify]"),
        || Ok(()),
        Duration::from_secs(timeout),
    )
}
fn flow(site: &Site, n: &Counts) {
    let mut s = Session::open(Vendor::Edge, true, site).unwrap();
    open_order(&mut s);
    s.begin_set(note_check()).unwrap();
    edit(&mut s, false);
    fill(&mut s);
    let before = n.order.load(Ordering::SeqCst);
    assert_eq!(save(&mut s, 10), Effect::Done);
    assert_eq!(n.order.load(Ordering::SeqCst), before + 2);
    assert_eq!(s.begin_set(note_check()), Err(Error::AlreadyThere));
    assert_eq!(
        s.press_set(
            Css("[name=modify]"),
            || panic!("unexpected intent"),
            Duration::from_secs(5)
        ),
        Effect::NotDone(Error::WrongControl)
    );
    assert!(s.read_text(Css("#note")).unwrap() == MARK);
    assert_eq!(n.modify.load(Ordering::SeqCst), 1);
    assert_eq!(n.cancel.load(Ordering::SeqCst), 0);
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
    s.close().unwrap();
}

#[test]
fn one_note() {
    if parent("fixture::orders::one_note") {
        return;
    }
    let (site, n) = shop(Mode::Normal);
    flow(&site, &n);
}

#[test]
fn refusals() {
    if parent("fixture::orders::refusals") {
        return;
    }
    let (site, n) = shop(Mode::Normal);
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    s.swap_before_secret = true;
    assert_eq!(login(&mut s, PASSWORD), Login::Unknown);
    assert_eq!(n.login.load(Ordering::SeqCst), 0);
    s.close().unwrap();
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    assert_eq!(login(&mut s, "wrong"), Login::Refused);
    assert_eq!(n.login.load(Ordering::SeqCst), 1);
    s.close().unwrap();
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    open_order(&mut s);
    s.begin_set(note_check()).unwrap();
    edit(&mut s, false);
    for selector in ["[hidden]", "[disabled]", "[readonly]", "#invisible"] {
        assert_eq!(s.fill(Css(selector), CANARY), Err(Error::Inactive));
    }
    assert_eq!(s.fill(Css("#short"), CANARY), Err(Error::Readback));
    assert_eq!(
        s.press(
            Css("button"),
            || panic!("unexpected intent"),
            check(2, Css("#note")),
            Duration::from_secs(5)
        ),
        Effect::NotDone(Error::Ambiguous(2))
    );
    fill(&mut s);
    assert_eq!(
        s.press_set(
            Css("[name=modify]"),
            || Err(Error::Stopped),
            Duration::from_secs(5)
        ),
        Effect::NotDone(Error::Stopped)
    );
    s.begin_set(note_check()).unwrap();
    edit(&mut s, false);
    fill(&mut s);
    s.change_action().unwrap();
    assert_eq!(save(&mut s, 5), Effect::NotDone(Error::Changed));
    s.close().unwrap();
    assert_eq!(n.modify.load(Ordering::SeqCst), 0);
    for mode in [Mode::Expired, Mode::Foreign] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, mode == Mode::Expired);
        if mode == Mode::Foreign {
            fill(&mut s);
        }
        assert_eq!(
            save(&mut s, 5),
            Effect::NotDone(if mode == Mode::Expired {
                Error::Missing
            } else {
                Error::Navigation("unsafe action")
            })
        );
        s.close().unwrap();
        assert_eq!(
            n.modify.load(Ordering::SeqCst) + n.cancel.load(Ordering::SeqCst),
            0
        );
    }
}

#[test]
fn uncertain() {
    if parent("fixture::orders::uncertain") {
        return;
    }
    for (mode, stop) in [
        (Mode::Slow, false),
        (Mode::Slow, true),
        (Mode::Redirect, false),
    ] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, false);
        fill(&mut s);
        let worker = stop.then(|| {
            let kill = s.stop.clone();
            let observed = n.clone();
            thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(8);
                while observed.modify.load(Ordering::SeqCst) == 0 && Instant::now() < end {
                    thread::sleep(Duration::from_millis(5));
                }
                kill.stop().unwrap();
            })
        });
        assert_eq!(save(&mut s, if stop { 10 } else { 2 }), Effect::Unknown);
        if let Some(worker) = worker {
            worker.join().unwrap();
        }
        assert!(s.go(2, Ready::Complete).is_err());
        s.close().unwrap();
        assert_eq!(n.modify.load(Ordering::SeqCst), 1);
        assert_eq!(n.other.load(Ordering::SeqCst), 0);
    }
}

#[test]
#[ignore = "NOT TESTED outside hosted Windows with a disposable trusted root"]
fn trusted_https() {
    if parent("fixture::orders::trusted_https") {
        return;
    }
    assert!(std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted"));
    let (mut site, n) = shop(Mode::Normal);
    let root = tempfile::tempdir().unwrap();
    let mut server = std::process::Command::new(r"C:\Program Files\PowerShell\7\pwsh.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("../trusted-server.ps1"),
        ])
        .env(
            "FIXTURE_PORT",
            site.origin.base().rsplit(':').next().unwrap(),
        )
        .current_dir(root.path())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    let port = root.path().join("port");
    while !port.is_file() {
        assert!(server.try_wait().unwrap().is_none() && Instant::now() < end);
        thread::sleep(Duration::from_millis(50));
    }
    site.origin = Origin::tls_fixture(std::fs::read_to_string(port).unwrap().parse().unwrap());
    flow(&site, &n);
    assert!(std::fs::read_to_string(root.path().join("sni")).unwrap() == "ok");
    std::fs::write(root.path().join("stop"), []).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while server.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(30));
    }
    site.verify();
    std::fs::write(std::env::var_os("FIXTURE_DONE").unwrap(), b"complete").unwrap();
}

#[test]
fn reused_connection() {
    if parent("fixture::orders::reused_connection") {
        return;
    }
    for mode in [Mode::Retry408, Mode::RetryClose] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, false);
        fill(&mut s);
        let outcome = save(&mut s, 6);
        s.close().unwrap();
        let count = n.modify.load(Ordering::SeqCst);
        let reused = n.reused.load(Ordering::SeqCst);
        eprintln!(
            "retry probe {} reused={reused} posts={count} {outcome:?}",
            if mode == Mode::Retry408 {
                "408"
            } else {
                "close"
            }
        );
        assert!(reused && count >= 1 && n.marked.load(Ordering::SeqCst));
        assert!(matches!(outcome, Effect::Unknown | Effect::Done));
        assert_eq!(n.cancel.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn changed_entries() {
    if parent("fixture::orders::changed_entries") {
        return;
    }
    for (mode, focus) in [
        (Mode::Normal, true),
        (Mode::Normal, false),
        (Mode::External, false),
    ] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, false);
        if mode == Mode::External {
            assert_eq!(s.fill(Css("textarea"), MARK), Err(Error::WrongControl));
        } else {
            fill(&mut s);
            assert_eq!(s.swap_in_intent(focus), Effect::NotDone(Error::Changed));
        }
        s.close().unwrap();
        assert_eq!(
            n.modify.load(Ordering::SeqCst) + n.cancel.load(Ordering::SeqCst),
            0
        );
    }
}

#[test]
fn unsafe_answers() {
    if parent("fixture::orders::unsafe_answers") {
        return;
    }
    for mode in [
        Mode::Meta,
        Mode::Header,
        Mode::Unauthorized,
        Mode::Chain,
        Mode::Empty,
    ] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, false);
        fill(&mut s);
        let before = n.order.load(Ordering::SeqCst);
        assert_eq!(save(&mut s, 6), Effect::Unknown);
        s.close().unwrap();
        assert_eq!(n.modify.load(Ordering::SeqCst), 1);
        assert_eq!(n.other.load(Ordering::SeqCst), 0);
        assert_eq!(
            n.order.load(Ordering::SeqCst) - before,
            if mode == Mode::Chain { 2 } else { 0 }
        );
    }
}

#[test]
fn outside_edit_stops_form() {
    if parent("fixture::orders::outside_edit_stops_form") {
        return;
    }
    let (site, n) = shop(Mode::Normal);
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    assert_eq!(login(&mut s, PASSWORD), Login::SignedIn);
    s.fill(Css("#outside"), MARK).unwrap();
    assert_eq!(
        s.press(
            Css("#row7"),
            || panic!("unexpected intent"),
            Check {
                follow: &[("/order", &[("id", QueryValue::Exact("7"))])],
                ..check(2, Css("#note"))
            },
            Duration::from_secs(5),
        ),
        Effect::NotDone(Error::Changed)
    );
    s.close().unwrap();
    assert_eq!(n.order.load(Ordering::SeqCst), 0);
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
}

#[test]
fn get_policy_and_form_query() {
    if parent("fixture::orders::get_policy_and_form_query") {
        return;
    }
    let (site, n) = shop(Mode::ReadPolicy);
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    assert_eq!(login(&mut s, PASSWORD), Login::SignedIn);
    let read = || Check {
        follow: &[
            (
                "/order",
                &[
                    ("action", QueryValue::Exact("edit")),
                    ("id", QueryValue::Plain),
                ],
            ),
            ("/read-redirect", &[]),
            ("/read-redirect-denied", &[]),
        ],
        ..check(2, Css("#note"))
    };
    let wait = Duration::from_secs(10);
    assert_eq!(
        s.press(
            Css("#read"),
            || panic!("unexpected intent"),
            check(2, Css("#note")),
            wait
        ),
        Effect::NotDone(Error::WrongControl)
    );
    for selector in ["#denied", "#charset"] {
        s.go(1, Ready::Complete).unwrap();
        assert_eq!(
            s.press(Css(selector), || panic!("unexpected intent"), read(), wait),
            Effect::NotDone(Error::WrongControl)
        );
    }
    s.go(1, Ready::Complete).unwrap();
    for (i, selector) in ["#read", "#replace", "#redirect"].into_iter().enumerate() {
        assert_eq!(
            s.press(Css(selector), || Ok(()), read(), wait),
            Effect::Done
        );
        assert_eq!(n.allowed_reads.load(Ordering::SeqCst), i + 1);
        s.go(1, Ready::Complete).unwrap();
    }
    assert_eq!(
        s.press(Css("#redirect-denied"), || Ok(()), read(), wait),
        Effect::Unknown
    );
    s.close().unwrap();
    assert_eq!(n.allowed_reads.load(Ordering::SeqCst), 3);
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
}

#[test]
fn login_keeps_original_submitter() {
    if parent("fixture::orders::login_keeps_original_submitter") {
        return;
    }
    let (site, n) = shop(Mode::LoginSwap);
    let mut s = Session::open(Vendor::Edge, true, &site).unwrap();
    s.go(0, Ready::Complete).unwrap();
    assert_eq!(
        s.sign_in(
            (Css("[name=u]"), "reader"),
            Css("[name=p]"),
            Css("body:has(input:placeholder-shown) #login, body:not(:has(input:placeholder-shown)) #replacement"),
            Secret::new(PASSWORD.as_bytes().to_vec()),
            (1, Css("table"), Css("#refused")),
            || panic!("unexpected intent"),
        ),
        Login::Unknown
    );
    s.close().unwrap();
    assert_eq!(n.login.load(Ordering::SeqCst), 0);
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
}
