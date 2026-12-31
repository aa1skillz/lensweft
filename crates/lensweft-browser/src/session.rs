#[cfg(windows)]
use super::windows::{Stop, Vendor};
use super::*;
use serde_json::json;
#[cfg(windows)]
use std::io::{BufReader, Write};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub enum Target<'a> {
    Css(&'a str),
    Role(&'a str, &'a str),
}
#[derive(Clone, Copy)]
pub enum Ready {
    Interactive,
    Complete,
}

pub struct Session {
    #[cfg(windows)]
    pub stop: Stop,
    cancelled: Arc<AtomicBool>,
    tx: mpsc::SyncSender<Vec<u8>>,
    rx: mpsc::Receiver<Result<Value>>,
    id: u64,
    session: String,
    primary: String,
    main: String,
    pending: Option<String>,
    pub blocked: usize,
    lifecycle: Vec<(String, String)>,
    pages: [String; 2],
    loaded: Option<(usize, String)>,
}

#[cfg(windows)]
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.stop();
    }
}

fn identifier(v: &Value) -> Result<&str> {
    v.as_str().filter(|s| !s.is_empty()).ok_or(Error::Protocol)
}

fn positive(v: &Value) -> Result<u64> {
    v.as_u64().filter(|n| *n > 0).ok_or(Error::Protocol)
}

fn validate_node(n: &Value, full: bool) -> Result<()> {
    positive(&n["backendNodeId"])?;
    identifier(&n["nodeName"])?;
    let kind = positive(&n["nodeType"])?;
    n["nodeValue"].as_str().ok_or(Error::Protocol)?;
    if kind == 1 {
        n["childNodeCount"].as_u64().ok_or(Error::Protocol)?;
    }
    if full {
        for child in children(n)? {
            validate_node(child, true)?;
        }
    }
    Ok(())
}

impl Session {
    #[cfg(windows)]
    pub fn open(vendor: Vendor, headless: bool, site: &fixture::Site) -> Result<Self> {
        Self::connect(windows::start(vendor, headless)?, site.pages())
    }

    #[cfg(windows)]
    fn connect(
        (stop, read, mut write): (Stop, std::fs::File, std::fs::File),
        pages: [String; 2],
    ) -> Result<Self> {
        let (tx, out) = mpsc::sync_channel::<Vec<u8>>(16);
        let (input, rx) = mpsc::sync_channel(32);
        thread::spawn(move || {
            let mut reader = BufReader::new(read);
            loop {
                let msg = frame(&mut reader);
                let failed = msg.is_err();
                if input.send(msg).is_err() || failed {
                    break;
                }
            }
        });
        thread::spawn(move || {
            while let Ok(bytes) = out.recv_timeout(Duration::from_secs(90)) {
                if write.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        Self::configure(tx, rx, pages, stop.cancelled.clone(), stop)
    }

    fn configure(
        tx: mpsc::SyncSender<Vec<u8>>,
        rx: mpsc::Receiver<Result<Value>>,
        pages: [String; 2],
        cancelled: Arc<AtomicBool>,
        #[cfg(windows)] stop: Stop,
    ) -> Result<Self> {
        let mut s = Self {
            #[cfg(windows)]
            stop,
            cancelled,
            tx,
            rx,
            id: 0,
            session: String::new(),
            primary: String::new(),
            main: String::new(),
            pending: None,
            blocked: 0,
            lifecycle: vec![],
            pages,
            loaded: None,
        };
        let end = Instant::now() + Duration::from_secs(20);
        let guard = json!({"autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true,
            "filter":[{"type":"browser","exclude":true},{"type":"tab","exclude":true},{}]});
        s.call("Target.setAutoAttach", guard.clone(), end)?;
        // Claim the sole startup page in our own private pipe. No second
        // unguarded tab and no adoption of an existing user's browser.
        let targets = s.call(
            "Target.getTargets",
            json!({"filter":[{"type":"page"}]}),
            end,
        )?;
        let target = one(&targets["targetInfos"])?;
        if target["type"] != "page" || target["url"] != "about:blank" {
            return Err(Error::Navigation);
        }
        let id = identifier(&target["targetId"])?;
        if !s.primary.is_empty() && id != s.primary {
            return Err(Error::Navigation);
        }
        s.primary = id.into();
        let attach = s.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
            end,
        )?;
        s.session = identifier(&attach["sessionId"])?.into();
        s.call("Target.setAutoAttach", guard, end)?;
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Page.setLifecycleEventsEnabled", json!({"enabled":true})),
            (
                "Emulation.setScriptExecutionDisabled",
                json!({"value":true}),
            ),
            ("Network.setBypassServiceWorker", json!({"bypass":true})),
            ("Page.setDownloadBehavior", json!({"behavior":"deny"})),
            (
                "Fetch.enable",
                json!({"patterns":[{"urlPattern":"*","requestStage":"Request"}]}),
            ),
        ] {
            s.call(method, params, end)?;
        }
        let tree = s.call("Page.getFrameTree", json!({}), end)?;
        s.main = identifier(&tree["frameTree"]["frame"]["id"])?.into();
        Ok(s)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        self.id += 1;
        let mut msg = json!({"id":self.id,"method":method,"params":params});
        if !self.session.is_empty() {
            msg["sessionId"] = json!(self.session);
        }
        let mut bytes = serde_json::to_vec(&msg).map_err(|_| Error::Protocol)?;
        if bytes.len() >= MAX_FRAME as usize {
            return Err(Error::Limit);
        }
        bytes.push(0);
        self.tx.try_send(bytes).map_err(|_| Error::Protocol)?;
        Ok(self.id)
    }

    fn receive(&mut self, end: Instant) -> Result<Value> {
        loop {
            if self.cancelled.load(Ordering::Acquire) {
                return Err(Error::Stopped);
            }
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or(Error::Timeout)?;
            let msg = match self.rx.recv_timeout(left.min(Duration::from_millis(20))) {
                Ok(Ok(v)) => v,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ if self.cancelled.load(Ordering::Acquire) => return Err(Error::Stopped),
                _ => return Err(Error::Protocol),
            };
            // Browser and child-session events must precede the session filter.
            // Nothing ever resumes an extra target. Revoke the entire Job,
            // including nested frames and workers, on the first attachment.
            if msg["method"] == "Target.attachedToTarget" {
                let p = &msg["params"];
                let info = &p["targetInfo"];
                // Existing pages are reported during setAutoAttach, before
                // discovery. Allow only one already-running startup page.
                if p["waitingForDebugger"] == false
                    && info["type"] == "page"
                    && info["url"] == "about:blank"
                {
                    let id = identifier(&info["targetId"])?;
                    if self.primary.is_empty() {
                        self.primary = id.into();
                    }
                    if self.primary == id {
                        continue;
                    }
                }
                self.cancelled.store(true, Ordering::Release);
                #[cfg(windows)]
                self.stop.stop()?;
                return Err(if p["waitingForDebugger"] == true {
                    Error::PausedTarget
                } else {
                    Error::Navigation
                });
            }
            if !self.session.is_empty() && msg["sessionId"] != self.session {
                continue;
            }
            if msg.get("error").is_some() {
                return Err(Error::Protocol);
            }
            if msg.get("id").is_some() {
                return Ok(msg);
            }
            let p = &msg["params"];
            match msg["method"].as_str() {
                Some("Fetch.requestPaused") => {
                    let id = identifier(&p["requestId"])?;
                    if admit(p, &self.main, &mut self.pending) {
                        self.send("Fetch.continueRequest", json!({"requestId":id}))?;
                    } else {
                        self.blocked += 1;
                        self.send(
                            "Fetch.failRequest",
                            json!({"requestId":id,"errorReason":"BlockedByClient"}),
                        )?;
                    }
                }
                Some("Page.lifecycleEvent") if p["frameId"] == self.main => {
                    if self.lifecycle.len() >= 64 {
                        return Err(Error::Limit);
                    }
                    self.lifecycle.push((
                        p["loaderId"].as_str().ok_or(Error::Protocol)?.into(),
                        p["name"].as_str().ok_or(Error::Protocol)?.into(),
                    ));
                    return Ok(msg);
                }
                Some("Page.frameAttached" | "Page.windowOpen" | "Inspector.detached") => {
                    return Err(Error::Navigation)
                }
                _ => {}
            }
        }
    }

    fn call(&mut self, method: &str, params: Value, end: Instant) -> Result<Value> {
        if Instant::now() >= end {
            return Err(Error::Timeout);
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        let id = self.send(method, params)?;
        loop {
            let mut msg = self.receive(end)?;
            if msg["id"] == id {
                return msg
                    .get_mut("result")
                    .filter(|v| v.is_object())
                    .map(Value::take)
                    .ok_or(Error::Protocol);
            }
        }
    }

    pub fn go(&mut self, page: usize, ready: Ready) -> Result<()> {
        self.loaded = None;
        let end = Instant::now() + Duration::from_secs(12);
        let url = self.pages.get(page).ok_or(Error::Navigation)?.clone();
        self.lifecycle.clear();
        self.pending = Some(url.clone());
        let nav = self.call("Page.navigate", json!({"url":url}), end);
        let allowed = self.pending.take().is_none();
        let nav = nav?;
        if !allowed || nav.get("errorText").is_some() || nav["frameId"] != self.main {
            return Err(Error::Navigation);
        }
        let loader = identifier(&nav["loaderId"])?;
        let event = match ready {
            Ready::Interactive => "DOMContentLoaded",
            Ready::Complete => "load",
        };
        while !self
            .lifecycle
            .iter()
            .any(|(l, e)| l == loader && e == event)
        {
            self.receive(end)?;
        }
        self.loaded = Some((page, loader.to_owned()));
        self.verify_document(end)
    }

    // A visible session can change documents independently. Never return
    // data from a different loader, even when the address is unchanged.
    fn verify_document(&mut self, end: Instant) -> Result<()> {
        let tree = self.call("Page.getFrameTree", json!({}), end)?;
        let (page, loader) = self.loaded.as_ref().ok_or(Error::Navigation)?;
        let frame = &tree["frameTree"]["frame"];
        if frame["id"] != self.main
            || frame["loaderId"] != *loader
            || frame["url"] != self.pages[*page]
        {
            self.loaded = None;
            return Err(Error::Navigation);
        }
        Ok(())
    }

    fn resolve(&mut self, target: &Target, end: Instant, depth: i32) -> Result<Value> {
        self.verify_document(end)?;
        let doc = self.call("DOM.getDocument", json!({"depth":0}), end)?;
        let root = positive(&doc["root"]["nodeId"])?;
        let key = match target {
            Target::Css(css) => {
                let res = self.call(
                    "DOM.querySelectorAll",
                    json!({"nodeId":root,"selector":css}),
                    end,
                )?;
                json!({"nodeId":positive(one(&res["nodeIds"])?)?,"depth":depth})
            }
            Target::Role(role, name) => {
                let res = self.call(
                    "Accessibility.queryAXTree",
                    json!({"nodeId":root,"role":role,"accessibleName":name}),
                    end,
                )?;
                let node = one(&res["nodes"])?;
                if node["ignored"] != false
                    || node["name"]["value"] != *name
                    || node["role"]["value"] != *role
                {
                    return Err(Error::Missing);
                }
                json!({"backendNodeId":positive(&node["backendDOMNodeId"])?,"depth":depth})
            }
        };
        let mut res = self.call("DOM.describeNode", key.clone(), end)?;
        self.verify_document(end)?;
        let node = res.get_mut("node").ok_or(Error::Protocol)?;
        validate_node(node, depth != 0)?;
        if node["nodeType"] != 1
            || (key.get("backendNodeId").is_some() && node["backendNodeId"] != key["backendNodeId"])
        {
            return Err(Error::Protocol);
        }
        Ok(node.take())
    }

    pub fn wait(&mut self, target: Target, timeout: Duration) -> Result<()> {
        let end = Instant::now() + timeout.min(Duration::from_secs(30));
        loop {
            match self.resolve(&target, end, 0) {
                Err(Error::Missing) => thread::sleep(
                    Duration::from_millis(20).min(end.saturating_duration_since(Instant::now())),
                ),
                other => return other.map(|_| ()),
            }
        }
    }

    pub fn read_text(&mut self, target: Target) -> Result<String> {
        text(&self.resolve(&target, Instant::now() + Duration::from_secs(5), -1)?)
    }
    pub fn read_table(&mut self, target: Target) -> Result<Table> {
        table(&self.resolve(&target, Instant::now() + Duration::from_secs(5), -1)?)
    }
    #[cfg(windows)]
    pub fn popup_probe(&mut self, site: &fixture::Site) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        // Adversarial harness only, before any fixture navigation. No script
        // is enabled on served pages. The only argument comes from the listener.
        let tree = self.call("Page.getFrameTree", json!({}), end)?;
        if tree["frameTree"]["frame"]["url"] != "about:blank" || self.loaded.is_some() {
            return Err(Error::Navigation);
        }
        let expression = format!(
            "window.open('http://{}/popup','_blank','popup')",
            site.probe()
        );
        self.call(
            "Emulation.setScriptExecutionDisabled",
            json!({"value":false}),
            end,
        )?;
        self.send(
            "Runtime.evaluate",
            json!({"expression":expression,"userGesture":true}),
        )?;
        // Require the actual paused-target event, not just Page.windowOpen.
        self.session.clear();
        loop {
            self.receive(end)?;
        }
    }
    #[cfg(windows)]
    pub fn close(self) -> Result<()> {
        self.stop.stop()
    }
}

// Exercise the real command pump on Linux. Events and acknowledgements
// deliberately arrive out of order, including a stale loader's readiness.
#[cfg(not(windows))]
#[test]
fn synthetic_pipe_transcript() {
    let (tx, commands) = mpsc::sync_channel::<Vec<u8>>(16);
    let (reply, rx) = mpsc::sync_channel(32);
    let cancelled = Arc::new(AtomicBool::new(false));
    let url = "http://127.0.0.1:1234/orders";
    let (done, completed) = mpsc::channel();
    thread::spawn(move || {
        let mut guarded = false;
        let mut pending_nav = None;
        let mut blocked = false;
        let mut loader = "new";
        while let Ok(bytes) = commands.recv_timeout(Duration::from_secs(2)) {
            let cmd = frame(&mut bytes.as_slice()).unwrap();
            let mut response = json!({"id":cmd["id"],"sessionId":cmd["sessionId"]});
            let params = &cmd["params"];
            let event = |method: &str, p: Value| {
                reply
                    .send(Ok(json!({"sessionId":"s","method":method,"params":p})))
                    .unwrap()
            };
            response["result"] = match cmd["method"].as_str().unwrap() {
                "Target.setAutoAttach" if cmd["sessionId"].is_null() => {
                    assert!(
                        params["waitForDebuggerOnStart"] == true && params["autoAttach"] == true
                    );
                    guarded = true;
                    event(
                        "Target.attachedToTarget",
                        json!({"waitingForDebugger":false,"targetInfo":{"targetId":"t","type":"page","url":"about:blank"}}),
                    );
                    json!({})
                }
                "Target.getTargets" => {
                    assert!(guarded);
                    json!({"targetInfos":[{"targetId":"t","type":"page","url":"about:blank"}]})
                }
                "Target.attachToTarget" => json!({"sessionId":"s"}),
                "Page.getFrameTree" => {
                    json!({"frameTree":{"frame":{"id":"f","loaderId":loader,"url":url}}})
                }
                "Page.navigate" => {
                    loader = "new";
                    pending_nav = Some(cmd["id"].clone());
                    for (id, route) in [("x", "http://127.0.0.1:1235/orders"), ("ok", url)] {
                        event(
                            "Fetch.requestPaused",
                            json!({"requestId":id,"frameId":"f","resourceType":"Document","request":{"method":"GET","url":route}}),
                        );
                    }
                    continue;
                }
                "Fetch.failRequest" => {
                    assert!(params["requestId"] == "x");
                    blocked = true;
                    json!({})
                }
                "Fetch.continueRequest" => {
                    assert!(blocked && params["requestId"] == "ok");
                    event(
                        "Page.lifecycleEvent",
                        json!({"frameId":"f","loaderId":"old","name":"load"}),
                    );
                    reply.send(Ok(json!({"sessionId":"s","id":pending_nav.take().unwrap(),"result":{"frameId":"f","loaderId":"new"}}))).unwrap();
                    for name in ["DOMContentLoaded", "load"] {
                        event(
                            "Page.lifecycleEvent",
                            json!({"frameId":"f","loaderId":"new","name":name}),
                        );
                    }
                    json!({})
                }
                "DOM.getDocument" => json!({"root":{"nodeId":1}}),
                "DOM.querySelectorAll" if params["selector"] == "#late" => json!({"nodeIds":[]}),
                "DOM.querySelectorAll" if params["selector"] == "#stale" => {
                    loader = "replaced";
                    json!({"nodeIds":[2]})
                }
                "DOM.querySelectorAll" if params["selector"] == "#null" => json!({"nodeIds":[5]}),
                "DOM.querySelectorAll" => json!({"nodeIds":[2]}),
                "Accessibility.queryAXTree" => {
                    json!({"nodes":[{"role":{"value":"heading"},"name":{"value":"Đơn"},"ignored":false,"backendDOMNodeId":3}]})
                }
                "DOM.describeNode" if params["backendNodeId"] == 3 => {
                    json!({"node":{"nodeType":1,"nodeName":"H1","nodeValue":"","backendNodeId":3,"childNodeCount":1,"children":[{"nodeName":"#text","nodeType":3,"backendNodeId":4,"nodeValue":"Đơn"}]}})
                }
                "DOM.describeNode" if params["nodeId"] == 5 => json!({"node":null}),
                "DOM.describeNode" => {
                    json!({"node":{"nodeName":"DIV","nodeType":1,"nodeValue":"","backendNodeId":2,"childNodeCount":0}})
                }
                _ => json!({}),
            };
            if reply.send(Ok(response)).is_err() {
                break;
            }
        }
        done.send(blocked).unwrap();
    });
    let mut s = Session::configure(tx, rx, [url.into(), url.into()], cancelled.clone()).unwrap();
    s.go(0, Ready::Complete).unwrap();
    assert_eq!(s.blocked, 1);
    assert_eq!(
        s.wait(Target::Css("#null"), Duration::from_secs(1)),
        Err(Error::Protocol)
    );
    assert!(s.read_text(Target::Role("heading", "Đơn")).unwrap() == "Đơn");
    assert_eq!(s.read_table(Target::Css("div")).err(), Some(Error::Shape));
    assert_eq!(
        s.read_text(Target::Css("#stale")).err(),
        Some(Error::Navigation)
    );
    s.go(1, Ready::Interactive).unwrap();
    assert_eq!(
        s.wait(Target::Css("#late"), Duration::from_millis(50)),
        Err(Error::Timeout)
    );
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cancelled.store(true, Ordering::Release);
    });
    assert_eq!(
        s.wait(Target::Css("#late"), Duration::from_secs(2)),
        Err(Error::Stopped)
    );
    drop(s);
    assert!(completed.recv_timeout(Duration::from_secs(3)).unwrap());
}

#[test]
fn malformed_proofs_fail_closed() {
    for v in [
        Value::Null,
        json!({}),
        json!({"nodeType":1,"nodeName":"DIV","backendNodeId":1,"nodeValue":"","childNodeCount":1}),
    ] {
        assert_eq!(validate_node(&v, true), Err(Error::Protocol));
    }
    assert!(identifier(&json!("")).is_err() && positive(&json!(0)).is_err());
}

#[cfg(not(windows))]
#[test]
fn extra_startup_target_revokes_session_before_discovery() {
    let (tx, commands) = mpsc::sync_channel::<Vec<u8>>(4);
    let (reply, rx) = mpsc::sync_channel(4);
    let cancelled = Arc::new(AtomicBool::new(false));
    for id in ["first", "extra"] {
        reply.send(Ok(json!({"method":"Target.attachedToTarget","params":{"waitingForDebugger":false,"targetInfo":{"targetId":id,"type":"page","url":"about:blank"}}}))).unwrap();
    }
    let result = Session::configure(tx, rx, Default::default(), cancelled.clone());
    assert!(matches!(result, Err(Error::Navigation)));
    assert!(cancelled.load(Ordering::Acquire));
    let first = commands.try_recv().unwrap();
    assert!(frame(&mut first.as_slice()).unwrap()["method"] == "Target.setAutoAttach");
    assert!(commands.try_recv().is_err());
}

#[cfg(windows)]
#[test]
fn existing_second_tab_closes_the_browser_job() {
    if Vendor::Edge.installed().is_none() {
        panic!("NOT TESTED: installed Edge unavailable");
    }
    let (stop, read, mut write) = windows::start(Vendor::Edge, true).unwrap();
    let profile = stop.profile.clone();
    // The pipe processes this request before the guard. No external navigation.
    write.write_all(b"{\"id\":900,\"method\":\"Target.createTarget\",\"params\":{\"url\":\"about:blank\"}}\0").unwrap();
    let result = Session::connect((stop, read, write), Default::default());
    assert!(matches!(
        result,
        Err(Error::Navigation | Error::PausedTarget)
    ));
    assert!(!profile.try_exists().unwrap());
}
