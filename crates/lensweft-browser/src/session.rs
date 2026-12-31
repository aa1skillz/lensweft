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

impl Session {
    #[cfg(windows)]
    pub fn open(vendor: Vendor, headless: bool, site: &fixture::Site) -> Result<Self> {
        let (stop, read, mut write) = windows::start(vendor, headless)?;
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
        Self::configure(tx, rx, site.pages(), stop.cancelled.clone(), stop)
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
            main: String::new(),
            pending: None,
            blocked: 0,
            lifecycle: vec![],
            pages,
            loaded: None,
        };
        let end = Instant::now() + Duration::from_secs(20);
        let target = s.call("Target.createTarget", json!({"url":"about:blank"}), end)?;
        let attach = s.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
            end,
        )?;
        s.session = attach["sessionId"]
            .as_str()
            .ok_or(Error::Protocol)?
            .to_owned();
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
        s.main = tree["frameTree"]["frame"]["id"]
            .as_str()
            .ok_or(Error::Protocol)?
            .to_owned();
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
                    let id = &p["requestId"];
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
        let loader = nav["loaderId"].as_str().ok_or(Error::Navigation)?;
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
        let root = &doc["root"]["nodeId"];
        let key = match target {
            Target::Css(css) => {
                let res = self.call(
                    "DOM.querySelectorAll",
                    json!({"nodeId":root,"selector":css}),
                    end,
                )?;
                json!({"nodeId":one(&res["nodeIds"])?,"depth":depth})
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
                json!({"backendNodeId":node["backendDOMNodeId"],"depth":depth})
            }
        };
        let mut res = self.call("DOM.describeNode", key, end)?;
        self.verify_document(end)?;
        res.get_mut("node").map(Value::take).ok_or(Error::Protocol)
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
                "Target.createTarget" => json!({"targetId":"t"}),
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
                "DOM.querySelectorAll" => json!({"nodeIds":[2]}),
                "Accessibility.queryAXTree" => {
                    json!({"nodes":[{"role":{"value":"heading"},"name":{"value":"Đơn"},"ignored":false,"backendDOMNodeId":3}]})
                }
                "DOM.describeNode" if params["backendNodeId"] == 3 => {
                    json!({"node":{"nodeName":"#text","nodeValue":"Đơn"}})
                }
                "DOM.describeNode" => json!({"node":{"nodeName":"DIV"}}),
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
