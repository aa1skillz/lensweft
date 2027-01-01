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
    CallerPages,
}

#[cfg(feature = "live-note")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiveFault {
    SignInAction,
    SaveAction,
    SaveFormAction,
    WrongOrder,
    DuplicateOrder,
    WrongSubmit,
    PausedBody,
    OtherCardLink,
    OtherCardText,
    EmptyEditLink,
}

#[derive(Default)]
struct Counts {
    #[cfg(feature = "live-note")]
    foreign_note: AtomicBool,
    #[cfg(feature = "live-note")]
    live_mark: std::sync::OnceLock<String>,
    #[cfg(feature = "live-note")]
    live_fault: std::sync::Mutex<Option<LiveFault>>,
    #[cfg(feature = "live-note")]
    all_posts: AtomicUsize,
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

const ORDER_TEXT: &str = "EXAMPLE-007";
const MARK: &str = "probe472";
const CANARY: &str = "privatePage683";
#[cfg(feature = "live-note")]
const FOREIGN_NOTE: &str = "foreign-canary875";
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
        let mut memo_token = 0_u64;
        let mut memo_note = "";
        let mut page_serial = 0_u64;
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
            #[cfg(feature = "live-note")]
            let fault = *n.live_fault.lock().unwrap();
            #[cfg(feature = "live-note")]
            let fixture_editor = fault.is_some_and(|fault| {
                !matches!(
                    fault,
                    LiveFault::SignInAction
                        | LiveFault::OtherCardLink
                        | LiveFault::OtherCardText
                        | LiveFault::EmptyEditLink
                )
            });
            #[cfg(not(feature = "live-note"))]
            let fixture_editor = false;
            #[cfg(feature = "live-note")]
            if line.starts_with("POST ") {
                n.all_posts.fetch_add(1, Ordering::SeqCst);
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
                "GET /index.php?mainmenu=home HTTP/1.1" if mode == Mode::CallerPages => {
                    if signed && cookie {
                        "<p id=signed-in>Signed in</p>".into()
                    } else {
                    let hidden = (0..16).map(|i| {
                        let value = if i % 2 == 0 { "sample" } else { "" };
                        format!(r#"<input type=hidden name=h{i} value="{value}">"#)
                    }).collect::<String>();
                    let action = "/index.php?mainmenu=home";
                    #[cfg(feature = "live-note")]
                    let action = if fault == Some(LiveFault::SignInAction) { "/other" } else { action };
                    format!(
                        r#"<p id=refused>Refused</p><form id=login method=post action="{action}">{hidden}<a href="/help.php">Help</a><img src="/blocked-logo"><br><div><input name=u><span><input name=p type=password></span></div><script>document.title = 'unexpected';</script><input type=submit value="Sign in"></form>"#
                    )
                    }
                }
                "POST /index.php?mainmenu=home HTTP/1.1" if mode == Mode::CallerPages => {
                    n.login.fetch_add(1, Ordering::SeqCst);
                    let expected = (0..16).map(|i| {
                        let value = if i % 2 == 0 { "sample" } else { "" };
                        format!("h{i}={value}&")
                    }).collect::<String>() + &format!("u=reader&p={PASSWORD}");
                    signed = bytes == expected.as_bytes();
                    if signed {
                        headers = "Set-Cookie: session=ok; HttpOnly; SameSite=Strict\r\n";
                        "<p id=signed-in>Signed in</p>".into()
                    } else {
                        "<p id=refused>Refused</p>".into()
                    }
                }
                "GET /list.php HTTP/1.1" if mode == Mode::CallerPages && signed && cookie => {
                    let id = 7;
                    #[cfg(feature = "live-note")]
                    let id = if fault == Some(LiveFault::OtherCardLink) { 8 } else { id };
                    format!(r#"<form><table id=records>
                        <tr><td><input type=search></td><td><select><option>Any</option></select>
                        <button>Filter</button><script>document.title = 'unexpected';</script></td></tr>
                        <tr><th></th><th>Order</th></tr>
                        <tr><td><input type=checkbox name=pick value=7></td><!-- cells -->
                        <td><a id=open-order href="/card.php?id={id}&amp;save_lastsearch_values=1">{ORDER_TEXT}</a></td></tr>
                        <tr><td>Total</td><td>1</td></tr></table></form>"#)
                }
                "GET /card.php?id=7&save_lastsearch_values=1 HTTP/1.1"
                | "GET /card.php?id=8&save_lastsearch_values=1 HTTP/1.1" if mode == Mode::CallerPages && signed && cookie => {
                    let order = if line.contains("id=8&") { "EXAMPLE-008" } else { ORDER_TEXT };
                    #[cfg(feature = "live-note")]
                    let order = if fault == Some(LiveFault::OtherCardText) { "EXAMPLE-008" } else { order };
                    format!(r#"<h1 id=order>{order}</h1><a id=open-note href="/memo/note.php?id=7">Notes</a>"#)
                }
                "GET /memo/note.php?id=7 HTTP/1.1" if mode == Mode::CallerPages && ((signed && cookie) || fixture_editor) => {
                    memo_token += 1;
                    n.order.fetch_add(1, Ordering::SeqCst);
                    #[cfg(feature = "live-note")]
                    let note = if n.foreign_note.load(Ordering::SeqCst) { FOREIGN_NOTE } else { memo_note };
                    #[cfg(not(feature = "live-note"))]
                    let note = memo_note;
                    let (style, icon) = ("", r#"<span style="float:right"></span>"#);
                    #[cfg(feature = "live-note")]
                    let (style, icon) = if fault == Some(LiveFault::EmptyEditLink) {
                        (r#"style="display:inline-block;width:0;height:0""#, "")
                    } else {
                        (style, icon)
                    };
                    format!(r#"<h1 id=order>{ORDER_TEXT}</h1><table><tr><td id=note style="padding:0">{note}</td></tr></table><a id=edit {style} href="/memo/note.php?action=editnote_private&amp;id=7&amp;token={memo_token}">{icon}</a>"#)
                }
                request if mode == Mode::CallerPages && ((signed && cookie) || fixture_editor) &&
                    (request == "GET /memo/editor.php HTTP/1.1" ||
                        request == format!("GET /memo/note.php?action=editnote_private&id=7&token={memo_token} HTTP/1.1")) =>
                {
                    n.edit.fetch_add(1, Ordering::SeqCst);
                    let (action, submit) = ("/memo/note.php", "");
                    #[cfg(feature = "live-note")]
                    let (action, submit) = match fault {
                        Some(LiveFault::SaveAction) => ("/other", submit),
                        Some(LiveFault::SaveFormAction) => (action, r#"formaction="/other""#),
                        _ => (action, submit),
                    };
                    let (id, extra, button) = (7, "", "modify");
                    #[cfg(feature = "live-note")]
                    let (id, extra, button) = match fault {
                        Some(LiveFault::WrongOrder) => (8, extra, button),
                        Some(LiveFault::DuplicateOrder) => (id, r#"<input type=hidden name=id value=7>"#, button),
                        Some(LiveFault::WrongSubmit) => (id, extra, "other"),
                        _ => (id, extra, button),
                    };
                    format!(r#"<h1 id=order>{ORDER_TEXT}</h1><form method=post action="{action}"><input type=hidden name=action value=save><input type=hidden name=token value={memo_token}><input type=hidden name=id value={id}>{extra}<textarea name=note>{memo_note}</textarea><input type=submit name={button} id=save value=yes {submit}><input type=submit name=cancel value=yes></form>"#)
                }
                "POST /memo/note.php HTTP/1.1" if mode == Mode::CallerPages && signed && cookie => {
                    n.modify.fetch_add(1, Ordering::SeqCst);
                    let packet = |mark| format!("action=save&token={memo_token}&id=7&note={mark}&modify=yes");
                    if bytes == packet(MARK).as_bytes() {
                        memo_note = MARK;
                    }
                    #[cfg(feature = "live-note")]
                    if let Some(mark) = n.live_mark.get() {
                        let encoded = mark.replace(' ', "+").replace(':', "%3A");
                        if bytes == packet(&encoded).as_bytes() {
                            memo_note = mark;
                        }
                    }
                    n.marked.store(!memo_note.is_empty(), Ordering::SeqCst);
                    "<p>Answer</p>".into()
                }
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
                let mut html = format!(r#"<link rel="icon" href="data:,">{html}"#);
                if mode == Mode::CallerPages {
                    page_serial += 1;
                    for i in 0..8 {
                        html.push_str(&format!(r#"<link rel=stylesheet href="/blocked/{page_serial}/{i}.css"><img src="/blocked/{page_serial}/{i}.png"><script src="/blocked/{page_serial}/{i}.js"></script>"#));
                    }
                    let filler = "x".repeat(90);
                    for _ in 0..860 {
                        html.push_str(&format!("<span hidden>{filler}</span>"));
                    }
                }
                html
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

#[test]
fn caller_pages_round_trip() {
    if parent("fixture::orders::caller_pages_round_trip") {
        return;
    }
    let (site, n) = shop(Mode::CallerPages);
    let setup = crate::session::Setup::new(
        site.origin.clone(),
        [
            "/index.php?mainmenu=home",
            "/list.php",
            "/card.php?id=7&save_lastsearch_values=1",
            "/memo/note.php?id=7",
            "/memo/editor.php",
        ]
        .map(str::to_owned)
        .into(),
        vec![
            ("/list.php".into(), vec![]),
            (
                "/card.php".into(),
                vec![
                    ("id".into(), QueryValue::Exact("7".into())),
                    (
                        "save_lastsearch_values".into(),
                        QueryValue::Exact("1".into()),
                    ),
                ],
            ),
            (
                "/memo/note.php".into(),
                vec![("id".into(), QueryValue::Exact("7".into()))],
            ),
            (
                "/memo/note.php".into(),
                vec![
                    (
                        "action".into(),
                        QueryValue::Exact("editnote_private".into()),
                    ),
                    ("id".into(), QueryValue::Exact("7".into())),
                    ("token".into(), QueryValue::Plain),
                ],
            ),
        ],
    )
    .unwrap();
    let mut s = Session::open(Vendor::Edge, true, setup).unwrap();
    s.go(0, Ready::Complete).unwrap();
    assert_eq!(
        s.sign_in(
            (Css("[name=u]"), "reader"),
            Css("[name=p]"),
            Css("#login input[type=submit]"),
            Secret::new(PASSWORD.as_bytes().to_vec()),
            (0, Css("#signed-in"), Css("#refused")),
            || Ok(()),
        ),
        Login::SignedIn
    );
    s.go(1, Ready::Complete).unwrap();
    let table = s.read_table(Css("#records")).unwrap();
    assert!(table.columns == ["Column 1", "Order"]);
    assert!(
        table.rows
            == [
                vec![String::new(), String::from(ORDER_TEXT)],
                vec![String::from("Total"), String::from("1")],
            ]
    );
    for (link, page, target) in [("#open-order", 2, "#order"), ("#open-note", 3, "#note")] {
        assert_eq!(
            s.press(
                Css(link),
                || Ok(()),
                check(page, Css(target)),
                Duration::from_secs(12)
            ),
            Effect::Done
        );
    }
    let expected = || Check {
        page: 3,
        target: Css("#note"),
        expected: Some(MARK),
    };
    s.begin_set(expected()).unwrap();
    assert_eq!(
        s.press(
            Css("#edit"),
            || Ok(()),
            check(4, Css("textarea")),
            Duration::from_secs(12)
        ),
        Effect::Done
    );
    s.fill(Css("textarea"), MARK).unwrap();
    assert_eq!(save(&mut s, 12), Effect::Done);
    assert!(s.read_text(Css("#note")).unwrap() == MARK);
    assert_eq!(s.begin_set(expected()), Err(Error::AlreadyThere));
    assert_eq!(s.blocked.len(), 64);
    assert!(s.blocked_overflow > 0);
    s.close().unwrap();
    assert_eq!(n.login.load(Ordering::SeqCst), 1);
    assert_eq!(n.modify.load(Ordering::SeqCst), 1);
    assert!(n.marked.load(Ordering::SeqCst));
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
}

fn order_setup(site: &Site) -> crate::session::Setup {
    crate::session::Setup::new(
        site.origin.clone(),
        ["/orders", "/next", "/order?id=7", "/edit?t=42"]
            .map(str::to_owned)
            .into(),
        vec![
            (
                "/order".into(),
                vec![("id".into(), QueryValue::Exact("7".into()))],
            ),
            (
                "/edit".into(),
                vec![("t".into(), QueryValue::Exact("42".into()))],
            ),
            (
                "/order".into(),
                vec![
                    ("action".into(), QueryValue::Exact("edit".into())),
                    ("id".into(), QueryValue::Plain),
                ],
            ),
            ("/read-redirect".into(), vec![]),
            ("/read-redirect-denied".into(), vec![]),
        ],
    )
    .unwrap()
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
            check(2, Css("#note")),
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
            check(
                3,
                if expired {
                    Css("#login")
                } else {
                    Css("textarea")
                }
            ),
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
    let mut s = Session::open(Vendor::Edge, true, order_setup(site)).unwrap();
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
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
    s.swap_before_secret = true;
    assert_eq!(login(&mut s, PASSWORD), Login::Unknown);
    assert_eq!(n.login.load(Ordering::SeqCst), 0);
    s.close().unwrap();
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
    assert_eq!(login(&mut s, "wrong"), Login::Refused);
    assert_eq!(n.login.load(Ordering::SeqCst), 1);
    s.close().unwrap();
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
        let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
        let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
    use crate::{
        fixture_tls::HOST,
        loopback_tls::{windows::TestRoot, Authority},
        windows::watchdog::parent_with,
    };

    const IDENTITY: &str = "LENSWEFT_EDGE_TLS_IDENTITY";
    if parent_with(
        "fixture::orders::trusted_https",
        &[CANARY, PASSWORD, MARK],
        |command, dir| {
            let started = Instant::now();
            let ca = Authority::new();
            let leaf = ca.server(HOST, false);
            std::fs::write(dir.join("leaf.der"), leaf.cert).unwrap();
            std::fs::write(dir.join("leaf.pkcs8"), leaf.key.secret_der()).unwrap();
            command.env(IDENTITY, dir);
            // The watchdog parent owns trust through worker panic or forced termination.
            let root = TestRoot::install(&ca.cert).expect("install temporary Edge TLS root");
            eprintln!(
                "Edge fixture trust ready: {} µs",
                started.elapsed().as_micros()
            );
            root
        },
    ) {
        return;
    }

    let dir = std::path::PathBuf::from(std::env::var_os(IDENTITY).unwrap());
    trusted_shop(Mode::Normal, &dir, flow);
    #[cfg(feature = "live-note")]
    trusted_shop(Mode::CallerPages, &dir, live_note_flow);
}

#[cfg(feature = "live-note")]
fn live_note_flow(site: &Site, n: &Counts) {
    for fault in [
        LiveFault::SignInAction,
        LiveFault::SaveAction,
        LiveFault::SaveFormAction,
        LiveFault::WrongOrder,
        LiveFault::DuplicateOrder,
        LiveFault::WrongSubmit,
        LiveFault::PausedBody,
    ] {
        *n.live_fault.lock().unwrap() = Some(fault);
        crate::live_note::run::fixture_refusal(
            site.origin.clone(),
            PASSWORD,
            fault == LiveFault::SignInAction,
            fault == LiveFault::PausedBody,
        );
        assert_eq!(n.all_posts.load(Ordering::SeqCst), 0, "{fault:?}");
    }
    for fault in [LiveFault::OtherCardLink, LiveFault::OtherCardText] {
        *n.live_fault.lock().unwrap() = Some(fault);
        let note_reads = n.order.load(Ordering::SeqCst);
        crate::live_note::run::fixture_order_refusal(site.origin.clone(), PASSWORD);
        assert_eq!(n.order.load(Ordering::SeqCst), note_reads, "{fault:?}");
        assert_eq!(n.modify.load(Ordering::SeqCst), 0, "{fault:?}");
    }
    *n.live_fault.lock().unwrap() = Some(LiveFault::EmptyEditLink);
    let editor_reads = n.edit.load(Ordering::SeqCst);
    crate::live_note::run::fixture_order_refusal(site.origin.clone(), PASSWORD);
    assert_eq!(n.edit.load(Ordering::SeqCst), editor_reads);
    assert_eq!(n.modify.load(Ordering::SeqCst), 0);

    *n.live_fault.lock().unwrap() = None;
    crate::live_note::run::fixture(
        site.origin.clone(),
        PASSWORD,
        &n.live_mark,
        FOREIGN_NOTE,
        &n.modify,
        &n.foreign_note,
    );
    assert_eq!(n.other.load(Ordering::SeqCst), 0);
}

fn trusted_shop(mode: Mode, dir: &std::path::Path, check: impl FnOnce(&Site, &Counts)) {
    use crate::{fixture_tls::BrowserTls, loopback_tls::Identity};
    use rustls::pki_types::PrivatePkcs8KeyDer;

    let (mut site, n) = shop(mode);
    let started = Instant::now();
    let identity = Identity {
        cert: std::fs::read(dir.join("leaf.der")).unwrap().into(),
        key: PrivatePkcs8KeyDer::from(std::fs::read(dir.join("leaf.pkcs8")).unwrap()).into(),
    };
    let port = site
        .origin
        .base()
        .rsplit_once(':')
        .unwrap()
        .1
        .parse::<u16>()
        .unwrap();
    let backend = (std::net::Ipv4Addr::LOCALHOST, port).into();
    let server = BrowserTls::start(identity, Some(backend));
    eprintln!(
        "Edge trusted TLS fixture ready: {} µs",
        started.elapsed().as_micros()
    );
    site.origin = Origin::tls_fixture(server.address().port());
    check(&site, &n);
    server.verify(false);
    site.verify();
}

#[test]
fn reused_connection() {
    if parent("fixture::orders::reused_connection") {
        return;
    }
    for mode in [Mode::Retry408, Mode::RetryClose] {
        let (site, n) = shop(mode);
        let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
        let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
        open_order(&mut s);
        s.begin_set(note_check()).unwrap();
        edit(&mut s, false);
        if mode == Mode::External {
            assert_eq!(s.fill(Css("textarea"), MARK), Err(Error::WrongControl));
        } else {
            fill(&mut s);
            assert_eq!(
                s.swap_in_intent(focus, || Ok(())),
                Effect::NotDone(Error::Changed)
            );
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
        let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
    assert_eq!(login(&mut s, PASSWORD), Login::SignedIn);
    s.fill(Css("#outside"), MARK).unwrap();
    assert_eq!(
        s.press(
            Css("#row7"),
            || panic!("unexpected intent"),
            check(2, Css("#note")),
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
    let mut empty = Session::open(Vendor::Edge, true, site.setup()).unwrap();
    assert_eq!(login(&mut empty, PASSWORD), Login::SignedIn);
    let wait = Duration::from_secs(10);
    assert_eq!(
        empty.press(
            Css("#read"),
            || panic!("unexpected intent"),
            check(2, Css("#note")),
            wait
        ),
        Effect::NotDone(Error::WrongControl)
    );
    empty.close().unwrap();
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
    assert_eq!(login(&mut s, PASSWORD), Login::SignedIn);
    let read = || check(2, Css("#note"));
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
    let mut s = Session::open(Vendor::Edge, true, order_setup(&site)).unwrap();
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
