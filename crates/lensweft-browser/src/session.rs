pub(crate) mod gate;
use gate::{Gate, Route};
pub(super) mod actions;

#[cfg(all(test, windows))]
use super::windows::watchdog::parent;
#[cfg(windows)]
use super::windows::{
    watchdog::{phase, Phase},
    Stop, Vendor,
};
use super::*;
use serde_json::json;
#[cfg(windows)]
use std::io::{BufReader, Write};
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use actions::Packet;
#[derive(Clone, Copy)]
pub enum Target<'a> {
    Css(&'a str),
    Role(&'a str, &'a str),
}
#[derive(Clone, Copy)]
pub enum Ready {
    #[cfg(test)]
    Interactive,
    Complete,
}

const MAX_BUILT_INS: usize = 2;
const MAX_PENDING_BLOCK_REPLIES: usize = 64;
#[cfg(any(test, windows))]
const INCOMING: usize = 128;
// The browser can pause a burst of its own requests at once and each needs an
// answer queued before the writer thread runs. Hold a full incoming queue twice over.
#[cfg(any(test, windows))]
const OUTGOING: usize = 2 * INCOMING;

type Identity = Arc<std::sync::OnceLock<(String, String)>>;

fn after_stop(result: Result<()>, fallback: Error) -> Error {
    if result.is_err() {
        Error::Cleanup
    } else {
        fallback
    }
}

pub(crate) type SaveForm = (std::collections::BTreeMap<String, String>, String);

pub struct Setup {
    origin: Origin,
    pages: Vec<String>,
    follow: gate::Follow,
    posts: Option<[String; 2]>,
    save_form: Option<SaveForm>,
}

impl Setup {
    #[cfg(test)]
    pub fn new(origin: Origin, pages: Vec<String>, follow: gate::Follow) -> Result<Self> {
        if !origin.is_loopback() {
            return Err(Error::Navigation("invalid setup"));
        }
        Self::validated(origin, pages, follow, None, None)
    }

    #[cfg(all(windows, feature = "live-note"))]
    pub(crate) fn confirmed(
        origin: Origin,
        pages: Vec<String>,
        follow: gate::Follow,
        posts: [String; 2],
        save_form: SaveForm,
        confirmation: &crate::live_note::Confirmed,
    ) -> Result<Self> {
        if !confirmation.matches(&origin) {
            return Err(Error::Navigation("invalid setup"));
        }
        Self::validated(origin, pages, follow, Some(posts), Some(save_form))
    }

    fn validated(
        origin: Origin,
        pages: Vec<String>,
        follow: gate::Follow,
        posts: Option<[String; 2]>,
        save_form: Option<SaveForm>,
    ) -> Result<Self> {
        if pages.is_empty()
            || pages.iter().any(|page| gate::query_pairs(page).is_none())
            || !gate::valid_rules(&follow)
            || posts
                .as_ref()
                .is_some_and(|posts| posts.iter().any(|p| gate::query_pairs(p).is_none()))
        {
            return Err(Error::Navigation("invalid setup"));
        }
        Ok(Self {
            origin,
            pages,
            follow,
            posts,
            save_form,
        })
    }

    fn check_post(&self, route: &Route, sign_in: bool) -> Result<()> {
        if route.method != "POST" {
            return Err(Error::WrongControl);
        }
        if let Some(posts) = &self.posts {
            let declared = self.origin.route("POST", &posts[usize::from(!sign_in)])?;
            if route != &declared {
                return Err(Error::WrongControl);
            }
        }
        Ok(())
    }

    fn page(&self, index: usize) -> Result<String> {
        let page = self
            .pages
            .get(index)
            .ok_or(Error::Navigation("unknown page"))?;
        Ok(format!("{}{page}", self.origin.base()))
    }
}

pub struct Session {
    #[cfg(windows)]
    pub stop: Stop,
    #[cfg(all(test, windows))]
    pub swap_before_secret: bool,
    cancelled: Arc<AtomicBool>,
    tx: mpsc::SyncSender<Packet>,
    rx: mpsc::Receiver<Result<Value>>,
    id: u64,
    session: String,
    primary: String,
    saw_attachment: bool,
    startup_background: Option<Vec<String>>,
    pub built_in_count: usize,
    main: String,
    pending: Option<String>,
    gate: Gate,
    body_query: Option<(u64, Value)>,
    before: Option<actions::StoredCheck>,
    submitted: Vec<String>,
    form: Option<Value>,
    edits: std::collections::BTreeMap<u64, String>,
    arrived: Option<(String, String)>,
    pub blocked: Vec<Error>,
    pub blocked_overflow: usize,
    pending_block_replies: BTreeSet<u64>,
    #[cfg(all(test, windows))]
    proxy_refused: bool,
    lifecycle: Vec<(String, String)>,
    setup: Setup,
    loaded: Option<(usize, String)>,
}

#[cfg(windows)]
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.stop();
    }
}

// Keep arbitrary CDP strings, including custom URL schemes, out of test logs.
fn refusal(check: &'static str, info: &Value, waiting: Option<bool>, stage: &'static str) -> Error {
    let kind = match info["type"].as_str() {
        Some("page") => "page",
        Some("tab") => "tab",
        Some("browser") => "browser",
        Some("iframe") => "iframe",
        Some("worker") => "worker",
        Some("shared_worker") => "shared_worker",
        Some("service_worker") => "service_worker",
        Some("background_page") => "background_page",
        Some("webview") => "webview",
        Some("other") => "other",
        Some(_) => "unknown",
        None => "missing",
    };
    let url_class = match info["url"].as_str() {
        None => "missing",
        Some("") => "empty",
        Some("about:blank") => "about:blank",
        Some(url) => match url.split_once(':').map(|(scheme, _)| scheme) {
            Some("http") => "http",
            Some("https") => "https",
            Some("about") => "about",
            Some("edge") => "edge",
            Some("chrome") => "chrome",
            Some("chrome-extension") => "chrome-extension",
            Some("chrome-untrusted") => "chrome-untrusted",
            Some("edge-untrusted") => "edge-untrusted",
            Some("file") => "file",
            Some("data") => "data",
            Some("blob") => "blob",
            Some("devtools") => "devtools",
            _ => "other",
        },
    };
    Error::Target {
        check,
        kind,
        waiting_for_debugger: waiting,
        url_class,
        stage,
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
    pub fn open(vendor: Vendor, headless: bool, setup: Setup) -> Result<Self> {
        Self::connect(windows::start(vendor, headless, &setup.origin)?, setup)
    }

    #[cfg(windows)]
    fn connect(
        (stop, read, mut write): (Stop, std::fs::File, std::fs::File),
        setup: Setup,
    ) -> Result<Self> {
        let (tx, out) = mpsc::sync_channel::<Packet>(OUTGOING);
        let (input, rx) = mpsc::sync_channel(INCOMING);
        let identity = Arc::new(std::sync::OnceLock::<(String, String)>::new());
        let watch = identity.clone();
        let kill = stop.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(read);
            loop {
                let msg = frame(&mut reader);
                let failed = msg.is_err();
                // Revoke even while the caller is idle or its event queue is full.
                let revoke = watch.get().is_some_and(|(session, primary)| {
                    msg.as_ref().is_ok_and(|m| lost(m, session, primary))
                });
                if failed || revoke {
                    let error = after_stop(
                        kill.stop(),
                        if revoke {
                            Error::Navigation("primary lost")
                        } else {
                            Error::Protocol
                        },
                    );
                    let _ = input.try_send(Err(error));
                    break;
                }
                if msg.as_ref().is_ok_and(unread) {
                    continue;
                }
                let delivery = input.try_send(msg);
                let full = matches!(delivery, Err(mpsc::TrySendError::Full(_)));
                if delivery.is_err() {
                    if !kill.cancelled.load(Ordering::Acquire) {
                        eprintln!(
                            "pipe revoked full={full} read_failed={failed} primary_lost={revoke}"
                        );
                    }
                    let _ = input.try_send(Err(after_stop(kill.stop(), Error::Stopped)));
                    break;
                }
            }
        });
        thread::spawn(move || {
            while let Ok(bytes) = out.recv_timeout(Duration::from_secs(90)) {
                if write.write_all(&bytes.0).is_err() {
                    break;
                }
            }
        });
        phase(Phase::Attach);
        Self::configure(tx, rx, setup, stop.cancelled.clone(), identity, stop)
            .map_err(|error| windows::startup_failure("DevTools attachment and setup", error))
    }

    fn configure(
        tx: mpsc::SyncSender<Packet>,
        rx: mpsc::Receiver<Result<Value>>,
        setup: Setup,
        cancelled: Arc<AtomicBool>,
        identity: Identity,
        #[cfg(windows)] stop: Stop,
    ) -> Result<Self> {
        let mut s = Self {
            #[cfg(windows)]
            stop,
            #[cfg(all(test, windows))]
            swap_before_secret: false,
            cancelled,
            tx,
            rx,
            id: 0,
            session: String::new(),
            primary: String::new(),
            saw_attachment: false,
            startup_background: Some(Vec::new()),
            built_in_count: 0,
            main: String::new(),
            pending: None,
            gate: Gate::Idle,
            body_query: None,
            before: None,
            submitted: vec![],
            form: None,
            edits: Default::default(),
            arrived: None,
            blocked: vec![],
            blocked_overflow: 0,
            pending_block_replies: BTreeSet::new(),
            #[cfg(all(test, windows))]
            proxy_refused: false,
            lifecycle: vec![],
            setup,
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
        if target["type"] != "page" {
            return Err(refusal("discovery type", target, None, "getTargets"));
        }
        if target["url"] != "about:blank" {
            return Err(refusal("discovery URL", target, None, "getTargets"));
        }
        let id = identifier(&target["targetId"])?;
        if !s.primary.is_empty() && id != s.primary {
            return Err(refusal("discovery identity", target, None, "getTargets"));
        }
        // Only discovery confirms the provisional page ID. End the exception
        // before any further event can arrive, even during a detach response.
        s.primary = id.into();
        let background = s.startup_background.take().ok_or(Error::Protocol)?;
        // The original profile is Chromium's default context. An InPrivate
        // startup tab must be the sole page and outside that context.
        let contexts = s.call("Target.getBrowserContexts", json!({}), end)?;
        if identifier(&contexts["defaultBrowserContextId"])?
            == identifier(&target["browserContextId"])?
        {
            return Err(Error::Navigation("normal profile"));
        }
        s.built_in_count = background.len();
        for session in background {
            // This is a browser command, never routed to the extension.
            s.call("Target.detachFromTarget", json!({"sessionId":session}), end)?;
        }
        s.call(
            "Browser.setDownloadBehavior",
            json!({"behavior":"deny","eventsEnabled":true}),
            end,
        )?;
        let attach = s.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
            end,
        )?;
        s.session = identifier(&attach["sessionId"])?.into();
        identity
            .set((s.session.clone(), s.primary.clone()))
            .map_err(|_| Error::Protocol)?;
        s.call("Target.setAutoAttach", guard, end)?;
        for (method, params) in [
            ("Page.enable", json!({})),
            ("Network.enable", json!({})),
            ("Network.setCacheDisabled", json!({"cacheDisabled":true})),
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
            return Err(self.stopped());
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
        self.tx
            .try_send(Packet(bytes))
            .map_err(|_| Error::Protocol)?;
        Ok(self.id)
    }

    fn stopped(&self) -> Error {
        #[cfg(windows)]
        return after_stop(self.stop.stop(), Error::Stopped);
        #[cfg(not(windows))]
        Error::Stopped
    }

    fn expired(&self) -> Error {
        self.cancelled.store(true, Ordering::Release);
        #[cfg(windows)]
        if self.stop.stop().is_err() {
            return Error::Cleanup;
        }
        Error::Timeout
    }
    fn receive(&mut self, end: Instant) -> Result<Value> {
        loop {
            if self.cancelled.load(Ordering::Acquire) {
                return Err(self.stopped());
            }
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or_else(|| self.expired())?;
            let mut msg = match self.rx.recv_timeout(left.min(Duration::from_millis(20))) {
                Ok(Ok(v)) => v,
                Ok(Err(Error::Cleanup)) => return Err(Error::Cleanup),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                _ if self.cancelled.load(Ordering::Acquire) => return Err(self.stopped()),
                _ => return Err(Error::Protocol),
            };
            // Browser and child-session events must precede the session filter.
            // Never resume another target. Unexpected attachments revoke the Job.
            if lost(&msg, &self.session, &self.primary) {
                self.cancelled.store(true, Ordering::Release);
                #[cfg(windows)]
                self.stop.stop()?;
                return Err(Error::Navigation("primary lost"));
            }
            if msg["method"] == "Target.attachedToTarget" {
                let p = &msg["params"];
                let info = &p["targetInfo"];
                let stage = if self.saw_attachment {
                    "later"
                } else {
                    "first"
                };
                self.saw_attachment = true;
                let waiting = p["waitingForDebugger"].as_bool();
                let id = info["targetId"].as_str().unwrap_or_default();
                // Hosted Edge can report an already-running component extension
                // before or after the initial page event. Only tolerate it in the
                // browser's startup inventory, before getTargets claims the page.
                let component = info["type"] == "background_page"
                    && waiting == Some(false)
                    && msg.get("sessionId").is_none()
                    && !id.is_empty()
                    && info["url"]
                        .as_str()
                        .is_some_and(|url| url.starts_with("chrome-extension://"));
                let check = if component && self.startup_background.is_some() {
                    let sessions = self.startup_background.as_mut().ok_or(Error::Protocol)?;
                    if sessions.len() < MAX_BUILT_INS {
                        sessions.push(identifier(&p["sessionId"])?.into());
                        continue;
                    }
                    "startup background limit"
                } else if info["type"] != "page" {
                    "attachment type"
                } else if id.is_empty() {
                    "missing attachment identity"
                } else if !self.primary.is_empty() && id != self.primary {
                    "additional page"
                } else if waiting != Some(false) {
                    "attachment waiting"
                } else if info["url"] != "about:blank" {
                    "attachment URL"
                } else {
                    self.primary = id.into();
                    continue;
                };
                self.cancelled.store(true, Ordering::Release);
                #[cfg(windows)]
                self.stop.stop()?;
                return Err(refusal(check, info, waiting, stage));
            }
            if msg["method"] == "Browser.downloadWillBegin" {
                return Err(Error::Navigation("download"));
            }
            if !self.session.is_empty() && msg["sessionId"] != self.session {
                continue;
            }
            // Keep pumping events and Enter acknowledgements while asking
            // for the exact body. A missing reply never grants admission.
            if self
                .body_query
                .as_ref()
                .is_some_and(|(id, _)| msg["id"] == *id)
            {
                let (_, mut paused) = self.body_query.take().ok_or(Error::Protocol)?;
                if msg.get("error").is_none() && msg["result"]["postData"].is_string() {
                    paused["params"]["request"]["postData"] = msg["result"]["postData"].take();
                }
                msg = paused;
            }
            if msg["id"]
                .as_u64()
                .is_some_and(|id| self.pending_block_replies.remove(&id))
            {
                // Chromium can cancel a blocked request before it handles failRequest.
                continue;
            }
            if msg.get("error").is_some() {
                return Err(Error::Protocol);
            }
            if self.gate.acknowledged(&msg) {
                return Err(Error::Changed);
            }
            if msg.get("id").is_some() {
                return Ok(msg);
            }
            let method = msg["method"].clone();
            let p = &mut msg["params"];
            match method.as_str() {
                Some("Network.requestWillBeSent") => gate::erase_body(&mut p["request"]),
                Some("Fetch.requestPaused") => {
                    let id = identifier(&p["requestId"])?.to_owned();
                    if matches!(self.gate, Gate::Armed(..))
                        && p["frameId"] == self.main
                        && p["resourceType"] == "Document"
                    {
                        if self.body_query.is_some() {
                            return Err(Error::Changed);
                        }
                        if p["request"]["method"] == "POST"
                            && p["request"].get("postDataEntries").is_none()
                            && p.get("networkId").is_some()
                        {
                            let network = p["networkId"].take();
                            p.as_object_mut()
                                .ok_or(Error::Protocol)?
                                .remove("networkId");
                            gate::erase_body(&mut p["request"]);
                            let query = self
                                .send("Network.getRequestPostData", json!({"requestId":network}))?;
                            self.body_query = Some((query, msg));
                            continue;
                        }
                    }
                    let decision = self.gate.continuation(
                        p,
                        &self.main,
                        &self.setup.origin,
                        &self.setup.follow,
                    );
                    gate::erase_body(&mut p["request"]);
                    if let Some(params) = decision? {
                        self.send("Fetch.continueRequest", params)?;
                        continue;
                    }
                    if admit(p, &self.main, &mut self.pending) {
                        self.send("Fetch.continueRequest", json!({"requestId":id}))?;
                    } else {
                        let kind = if p.get("redirectedRequestId").is_some() {
                            "redirect"
                        } else if p["resourceType"] == "Document" {
                            "navigation"
                        } else if p["resourceType"] == "Image" {
                            "image"
                        } else {
                            "resource"
                        };
                        let error = Error::Request {
                            kind,
                            class: self
                                .setup
                                .origin
                                .classify(identifier(&p["request"]["url"])?),
                        };
                        let refusal_id = self.send(
                            "Fetch.failRequest",
                            json!({"requestId":id,"errorReason":"BlockedByClient"}),
                        )?;
                        if matches!(self.gate, Gate::Armed(..))
                            && p["frameId"] == self.main
                            && p["resourceType"] == "Document"
                        {
                            self.gate = Gate::Refusing(refusal_id);
                            continue;
                        }
                        // At capacity, the usual strict reply handling still applies.
                        if self.pending_block_replies.len() < MAX_PENDING_BLOCK_REPLIES {
                            self.pending_block_replies.insert(refusal_id);
                        }
                        if self.blocked.len() < 64 {
                            self.blocked.push(error.clone());
                        } else {
                            self.blocked_overflow = self.blocked_overflow.saturating_add(1);
                        }
                        if matches!(kind, "redirect" | "navigation") {
                            return Err(error);
                        }
                    }
                }
                Some("Page.frameNavigated") if p["frame"]["id"] == self.main => {
                    self.arrived = Some((
                        identifier(&p["frame"]["url"])?.into(),
                        identifier(&p["frame"]["loaderId"])?.into(),
                    ));
                    return Ok(msg);
                }
                Some("Page.frameStoppedLoading")
                    if p["frameId"] == self.main && matches!(self.gate, Gate::Loaded(_)) =>
                {
                    if let Some((_, loader)) = &self.arrived {
                        if self.lifecycle.len() >= 64 {
                            return Err(Error::Limit);
                        }
                        self.lifecycle
                            .push((loader.clone(), "frameStoppedLoading".into()));
                        return Ok(msg);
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
                Some("Network.webSocketCreated") => {
                    self.cancelled.store(true, Ordering::Release);
                    #[cfg(windows)]
                    self.stop.stop()?;
                    return Err(Error::Request {
                        kind: "websocket",
                        class: self.setup.origin.classify(identifier(&p["url"])?),
                    });
                }
                Some("Page.downloadWillBegin") => return Err(Error::Navigation("download")),
                #[cfg(all(test, windows))]
                Some("Network.loadingFailed")
                    if p["type"] == "Document"
                        && p["errorText"] == "net::ERR_PROXY_CONNECTION_FAILED" =>
                {
                    self.proxy_refused = true;
                    return Ok(msg);
                }
                Some("Page.frameAttached") => return Err(Error::Navigation("frame attached")),
                Some("Page.windowOpen") => return Err(Error::Navigation("window open")),
                _ => {}
            }
        }
    }

    fn call(&mut self, method: &str, params: Value, end: Instant) -> Result<Value> {
        if Instant::now() >= end {
            return Err(self.expired());
        }
        if self.cancelled.load(Ordering::Acquire) {
            return Err(self.stopped());
        }
        #[cfg(windows)]
        phase(Phase::Reply);
        let id = self.send(method, params)?;
        self.reply(id, end)
    }
    fn reply(&mut self, id: u64, end: Instant) -> Result<Value> {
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
        #[cfg(windows)]
        phase(Phase::Navigate);
        self.navigate(page, self.setup.page(page)?, ready)
    }

    pub(super) fn navigate(&mut self, page: usize, url: String, ready: Ready) -> Result<()> {
        self.navigate_until(page, url, ready, Instant::now() + Duration::from_secs(12))
    }

    fn navigate_until(
        &mut self,
        page: usize,
        url: String,
        ready: Ready,
        end: Instant,
    ) -> Result<()> {
        if url != self.setup.page(page)? {
            return Err(Error::Navigation("unapproved URL"));
        }
        self.loaded = None;
        self.lifecycle.clear();
        self.form = None;
        self.edits.clear();
        self.pending = Some(url.clone());
        let nav = self.call("Page.navigate", json!({"url":url}), end);
        let allowed = self.pending.take().is_none();
        let nav = nav?;
        if !allowed {
            return Err(Error::Navigation("request not admitted"));
        }
        if nav["isDownload"] == true {
            return Err(Error::Navigation("download"));
        }
        if nav["errorText"]
            .as_str()
            .is_some_and(|e| e.starts_with("net::ERR_CERT_"))
        {
            return Err(Error::Navigation("certificate"));
        }
        if nav.get("errorText").is_some() {
            return Err(navigation_error(&nav));
        }
        if nav["frameId"] != self.main {
            return Err(Error::Navigation("navigate frame"));
        }
        let loader = identifier(&nav["loaderId"])?;
        let event = match ready {
            #[cfg(test)]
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
        let (page, loader) = self
            .loaded
            .as_ref()
            .ok_or(Error::Navigation("no loaded document"))?;
        let frame = &tree["frameTree"]["frame"];
        if frame["id"] != self.main
            || frame["loaderId"] != *loader
            || frame["url"] != self.setup.page(*page)?
        {
            self.loaded = None;
            return Err(Error::Navigation("document changed"));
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

    #[cfg(test)]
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
        #[cfg(windows)]
        phase(Phase::Read);
        table(&self.resolve(&target, Instant::now() + Duration::from_secs(5), -1)?)
    }
    #[cfg(all(test, windows))]
    pub fn popup_probe(&mut self, site: &fixture::Site) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        // Adversarial harness only, before any fixture navigation. No script
        // is enabled on served pages. The only argument comes from the listener.
        let tree = self.call("Page.getFrameTree", json!({}), end)?;
        if tree["frameTree"]["frame"]["url"] != "about:blank" || self.loaded.is_some() {
            return Err(Error::Navigation("popup probe precondition"));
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
        // Require the actual paused-target event, not just Page.windowOpen,
        // which the page can report first. A real step stops at either one.
        loop {
            match self.receive(end) {
                Ok(_) | Err(Error::Navigation("window open")) => {}
                Err(error) => return Err(error),
            }
        }
    }
    #[cfg(windows)]
    pub fn close(self) -> Result<()> {
        phase(Phase::Stop);
        self.stop.stop()
    }
}

// Exercise the real command pump on Linux. Events and acknowledgements
// deliberately arrive out of order, including a stale loader's readiness.
#[cfg(not(windows))]
#[test]
fn synthetic_pipe_transcript() {
    replay(false, false);
}

#[cfg(not(windows))]
#[test]
fn background_after_open_revokes_the_job() {
    replay(true, false);
}

#[cfg(not(windows))]
fn component(index: usize, waiting: bool) -> Value {
    json!({"method":"Target.attachedToTarget","params":{"sessionId":format!("extension-{index}"),"waitingForDebugger":waiting,
        "targetInfo":{"type":"background_page","targetId":format!("bg-{index}"),"url":"chrome-extension://synthetic/background.html"}}})
}

#[cfg(not(windows))]
#[test]
fn primary_lost_during_configure() {
    replay(false, true);
}

#[cfg(not(windows))]
fn replay(late: bool, detach: bool) {
    let (tx, commands) = mpsc::sync_channel::<Packet>(16);
    let (reply, rx) = mpsc::sync_channel(32);
    let cancelled = Arc::new(AtomicBool::new(false));
    let identity = Identity::default();
    let watch = identity.clone();
    let url = "http://localhost:1234/orders";
    let (done, completed) = mpsc::channel();
    thread::spawn(move || {
        let mut detached = 0;
        let mut guarded = false;
        let mut protections = std::collections::BTreeSet::new();
        let mut pending_nav = None;
        let mut blocked = false;
        let mut loader = "new";
        let mut current = url.to_owned();
        while let Ok(bytes) = commands.recv_timeout(Duration::from_secs(2)) {
            let cmd = frame(&mut bytes.0.as_slice()).unwrap();
            let mut response = json!({"id":cmd["id"],"sessionId":cmd["sessionId"]});
            let params = &cmd["params"];
            let event = |method: &str, p: Value| {
                reply
                    .send(Ok(json!({"sessionId":"s","method":method,"params":p})))
                    .unwrap()
            };
            response["result"] = match cmd["method"].as_str().unwrap() {
                "Page.enable" => {
                    let (session, primary) = watch.get().unwrap();
                    assert!(lost(
                        &json!({"method":"Target.detachedFromTarget","params":{"sessionId":"s"}}),
                        session,
                        primary
                    ));
                    if detach {
                        event("Target.detachedFromTarget", json!({"sessionId":"s"}));
                        break;
                    }
                    json!({})
                }
                "Target.setAutoAttach" if cmd["sessionId"].is_null() => {
                    assert!(
                        params["waitForDebuggerOnStart"] == true && params["autoAttach"] == true
                    );
                    guarded = true;
                    reply.send(Ok(component(0, false))).unwrap();
                    event(
                        "Target.attachedToTarget",
                        json!({"waitingForDebugger":false,"targetInfo":{"targetId":"t","type":"page","url":"about:blank"}}),
                    );
                    reply.send(Ok(component(1, false))).unwrap();
                    json!({})
                }
                method @ ("Browser.setDownloadBehavior"
                | "Emulation.setScriptExecutionDisabled"
                | "Network.enable"
                | "Network.setBypassServiceWorker"
                | "Fetch.enable") => {
                    match method {
                        "Browser.setDownloadBehavior" => assert!(
                            cmd.get("sessionId").is_none()
                                && params["behavior"] == "deny"
                                && params["eventsEnabled"] == true
                        ),
                        "Emulation.setScriptExecutionDisabled" => assert!(params["value"] == true),
                        "Network.setBypassServiceWorker" => assert!(params["bypass"] == true),
                        "Fetch.enable" => assert!(
                            params["patterns"]
                                == json!([{"urlPattern":"*","requestStage":"Request"}])
                        ),
                        _ => {}
                    }
                    protections.insert(method.to_owned());
                    json!({})
                }
                "Target.detachFromTarget" => {
                    assert!(cmd.get("sessionId").is_none());
                    assert!(params["sessionId"] == format!("extension-{detached}"));
                    detached += 1;
                    json!({})
                }
                "Target.getBrowserContexts" => json!({"defaultBrowserContextId":"normal"}),
                "Target.getTargets" => {
                    assert!(guarded);
                    json!({"targetInfos":[{"targetId":"t","type":"page","url":"about:blank","browserContextId":"private"}]})
                }
                "Target.attachToTarget" => {
                    assert!(detached == 2 && params["targetId"] == "t");
                    json!({"sessionId":"s"})
                }
                "Page.getFrameTree" => {
                    json!({"frameTree":{"frame":{"id":"f","loaderId":loader,"url":current}}})
                }
                "Page.navigate" if late => {
                    reply.send(Ok(component(2, false))).unwrap();
                    break;
                }
                "Page.navigate" => {
                    assert_eq!(protections.len(), 5);
                    loader = "new";
                    current = params["url"].as_str().unwrap().to_owned();
                    pending_nav = Some(cmd["id"].clone());
                    for (id, route) in [
                        ("x", "http://127.0.0.1:1235/orders"),
                        ("ok", current.as_str()),
                    ] {
                        event(
                            "Fetch.requestPaused",
                            json!({"requestId":id,"frameId":"f","resourceType":if id=="ok" {"Document"} else {"Image"},"request":{"method":"GET","url":route}}),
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
    let configured = Session::configure(tx, rx, test_setup(), cancelled.clone(), identity);
    if detach {
        assert!(matches!(configured, Err(Error::Navigation("primary lost"))));
        assert!(cancelled.load(Ordering::Acquire));
        completed.recv_timeout(Duration::from_secs(3)).unwrap();
        return;
    }
    let mut s = configured.unwrap();
    assert_eq!(s.built_in_count, 2);
    if late {
        assert!(matches!(
            s.go(0, Ready::Complete),
            Err(Error::Target {
                check: "attachment type",
                kind: "background_page",
                ..
            })
        ));
        assert!(cancelled.load(Ordering::Acquire));
        completed.recv_timeout(Duration::from_secs(3)).unwrap();
        return;
    }
    s.go(0, Ready::Complete).unwrap();
    assert_eq!(
        s.blocked,
        [Error::Request {
            kind: "image",
            class: OriginClass::Other
        }]
    );
    assert_eq!(
        s.wait(Target::Css("#null"), Duration::from_secs(1)),
        Err(Error::Protocol)
    );
    assert!(s.read_text(Target::Role("heading", "Đơn")).unwrap() == "Đơn");
    assert_eq!(s.read_table(Target::Css("div")).err(), Some(Error::Shape));
    use actions::*;
    let missing = Target::Css("#late");
    assert_eq!(
        s.begin_set(Check {
            target: missing,
            page: 0,
            expected: None
        }),
        Err(Error::WrongControl)
    );
    assert_eq!(
        s.press_set(missing, || panic!(), Duration::from_secs(1)),
        Effect::NotDone(Error::WrongControl)
    );
    assert_eq!(s.fill(missing, ""), Err(Error::Missing));
    assert_eq!(s.choose(missing, ""), Err(Error::Missing));
    assert_eq!(
        s.press(
            missing,
            || panic!("unexpected intent"),
            Check {
                page: 0,
                target: missing,
                expected: None
            },
            Duration::from_secs(1)
        ),
        Effect::NotDone(Error::Missing)
    );
    assert_eq!(
        s.read_text(Target::Css("#stale")).err(),
        Some(Error::Navigation("document changed"))
    );
    s.go(1, Ready::Interactive).unwrap();
    assert_eq!(
        s.wait(Target::Css("#late"), Duration::from_millis(50)),
        Err(Error::Timeout)
    );
    assert!(cancelled.load(Ordering::Acquire));
    assert_eq!(
        s.wait(Target::Css("#late"), Duration::from_secs(2)),
        Err(Error::Stopped)
    );
    assert_eq!(
        s.sign_in(
            (missing, ""),
            missing,
            missing,
            Secret::new(vec![1]),
            (0, missing, missing),
            || panic!("unexpected intent")
        ),
        Login::Unknown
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
    let (tx, commands) = mpsc::sync_channel::<Packet>(4);
    let (reply, rx) = mpsc::sync_channel(4);
    let cancelled = Arc::new(AtomicBool::new(false));
    for id in ["first", "extra"] {
        reply.send(Ok(json!({"method":"Target.attachedToTarget","params":{"waitingForDebugger":false,"targetInfo":{"targetId":id,"type":"page","url":"about:blank"}}}))).unwrap();
    }
    let result = Session::configure(tx, rx, test_setup(), cancelled.clone(), Identity::default());
    assert_second_page(result);
    assert!(cancelled.load(Ordering::Acquire));
    let first = commands.try_recv().unwrap();
    assert!(frame(&mut first.0.as_slice()).unwrap()["method"] == "Target.setAutoAttach");
    assert!(commands.try_recv().is_err());
}

#[cfg(windows)]
#[test]
fn existing_second_tab_closes_the_browser_job() {
    if parent("session::existing_second_tab_closes_the_browser_job") {
        return;
    }
    if Vendor::Edge.installed().is_none() {
        panic!("NOT TESTED: installed Edge unavailable");
    }
    let site = fixture::Site::new();
    let single = Session::open(Vendor::Edge, true, site.setup()).unwrap();
    single.close().unwrap();
    let (stop, read, mut write) = windows::start(Vendor::Edge, true, site.origin()).unwrap();
    let profile = stop.profile.clone();
    // The pipe processes this request before the guard. No external navigation.
    write.write_all(b"{\"id\":900,\"method\":\"Target.createTarget\",\"params\":{\"url\":\"about:blank\"}}\0").unwrap();
    let result = Session::connect((stop, read, write), site.setup());
    assert_second_page(result);
    assert!(!profile.try_exists().unwrap());
}

#[cfg(test)]
fn assert_second_page(result: Result<Session>) {
    let error = result.err().expect("second page was admitted");
    assert!(
        matches!(
            error,
            Error::Target {
                check: "additional page",
                kind: "page",
                stage: "later",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn target_refusal_redacts_identifiers_and_routes() {
    let info = json!({"type":"page","url":"https://private.invalid/secret","targetId":"hidden"});
    let err = refusal("attachment URL", &info, Some(false), "first");
    assert_eq!(
        err,
        Error::Target {
            check: "attachment URL",
            kind: "page",
            waiting_for_debugger: Some(false),
            url_class: "https",
            stage: "first"
        }
    );
    for (url, class) in [
        ("", "empty"),
        ("about:blank", "about:blank"),
        ("edge://private", "edge"),
        ("secret:private", "other"),
    ] {
        assert!(
            matches!(refusal("attachment URL",&json!({"url":url}),None,"later"),Error::Target{url_class,..} if url_class==class)
        );
    }
}

#[cfg(not(windows))]
#[test]
fn refused_first_page_does_not_count_as_an_extra_tab() {
    let (tx, _commands) = mpsc::sync_channel(4);
    let (reply, rx) = mpsc::sync_channel(4);
    let cancelled = Arc::new(AtomicBool::new(false));
    reply.send(Ok(json!({"method":"Target.attachedToTarget","params":{"waitingForDebugger":false,"targetInfo":{"targetId":"first","type":"page","url":"edge://private.invalid/"}}}))).unwrap();
    let result = Session::configure(tx, rx, test_setup(), cancelled.clone(), Identity::default());
    assert_eq!(
        result.err(),
        Some(Error::Target {
            check: "attachment URL",
            kind: "page",
            waiting_for_debugger: Some(false),
            url_class: "edge",
            stage: "first"
        })
    );
    assert!(cancelled.load(Ordering::Acquire));
}

#[cfg(not(windows))]
#[test]
fn startup_exception_rejects_paused_excess_workers_and_wrong_scheme() {
    let mut worker = component(0, false);
    worker["params"]["targetInfo"]["type"] = json!("service_worker");
    let mut wrong = component(0, false);
    wrong["params"]["targetInfo"]["url"] = json!("https://synthetic.invalid/");
    for (events, expected) in [
        (vec![component(0, true)], "attachment type"),
        (vec![worker], "attachment type"),
        (vec![wrong], "attachment type"),
        (
            (0..=MAX_BUILT_INS).map(|i| component(i, false)).collect(),
            "startup background limit",
        ),
    ] {
        let (tx, commands) = mpsc::sync_channel(4);
        let (reply, rx) = mpsc::sync_channel(4);
        let cancelled = Arc::new(AtomicBool::new(false));
        for event in events {
            reply.send(Ok(event)).unwrap();
        }
        let result =
            Session::configure(tx, rx, test_setup(), cancelled.clone(), Identity::default());
        assert!(matches!(result,Err(Error::Target{check,..}) if check==expected));
        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(commands.try_iter().count(), 1);
    }
}

#[cfg(not(windows))]
fn test_setup() -> Setup {
    Setup::new(
        Origin::fixture("127.0.0.1:1234".parse().unwrap()),
        vec!["/orders".into(), "/next".into()],
        vec![],
    )
    .unwrap()
}

#[test]
fn errors_never_render_page_data() {
    let origin = Origin::fixture("127.0.0.1:1234".parse().unwrap());
    let url = "https://other.test/private?q=secret";
    let class = origin.classify(url);
    assert_eq!(class, OriginClass::Other);
    assert_eq!(
        origin.classify("http://localhost:1234/private"),
        OriginClass::Same
    );
    let info = json!({"url":url,"type":"page text"});
    for error in [
        Error::Request {
            kind: "image",
            class,
        },
        refusal("attachment type", &info, None, "first"),
        Error::Protocol,
        Error::Revoked,
        Error::RevocationUnknown,
        Error::RevocationTimeout,
        Error::Limit,
        Error::Missing,
        Error::Ambiguous(2),
        Error::Header,
        Error::Merged,
        Error::Shape,
        Error::Timeout,
        Error::Stopped,
        Error::Navigation("download"),
        #[cfg(windows)]
        Error::Launch,
        #[cfg(windows)]
        Error::Cleanup,
    ] {
        let output = format!("{error} {error:?}");
        for forbidden in ["other.test", "private", "secret", "page text"] {
            assert!(!output.contains(forbidden));
        }
    }
}

#[cfg(not(windows))]
#[test]
fn pipe_rejects_download_socket_and_each_worker_kind() {
    let mut cases = vec![
        (
            json!({"method":"Browser.downloadWillBegin","params":{"url":"https://other.test/private"}}),
            Error::Navigation("download"),
        ),
        (
            json!({"method":"Network.webSocketCreated","params":{"url":"wss://other.test/private?token"}}),
            Error::Request {
                kind: "websocket",
                class: OriginClass::Other,
            },
        ),
    ];
    for kind in ["worker", "shared_worker", "service_worker"] {
        let mut event = component(0, true);
        event["params"]["targetInfo"]["type"] = json!(kind);
        cases.push((
            event,
            Error::Target {
                check: "attachment type",
                kind,
                waiting_for_debugger: Some(true),
                url_class: "chrome-extension",
                stage: "first",
            },
        ));
    }
    for (event, expected) in cases {
        let (tx, commands) = mpsc::sync_channel(4);
        let (reply, rx) = mpsc::sync_channel(4);
        reply.send(Ok(event)).unwrap();
        drop(reply);
        let result = Session::configure(
            tx,
            rx,
            test_setup(),
            Arc::new(AtomicBool::new(false)),
            Identity::default(),
        );
        assert_eq!(result.err(), Some(expected));
        assert_eq!(commands.try_iter().count(), 1);
    }
}

#[cfg(all(test, windows))]
impl Session {
    pub fn attempt(&mut self) -> Result<()> {
        self.go(0, Ready::Complete)?;
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(error) = self.blocked.iter().find(|e| {
                matches!(
                    e,
                    Error::Request {
                        kind: "image",
                        class: OriginClass::Other
                    }
                )
            }) {
                return Err(error.clone());
            }
            self.receive(end)?;
        }
    }

    // Deliberately remove the tab guard for this local-only negative control.
    // Require the browser's own proxy error, never a timeout or generic failure.
    pub fn proxy_probe(&mut self, site: &fixture::Site) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(15);
        self.call("Fetch.disable", json!({}), end)?;
        let port = site.probe().port();
        let control = self.setup.page(0)?;
        let same_port = control.replace("localhost", "127.0.0.1");
        for url in [
            control.clone(),
            format!("http://localhost:{port}/probe"),
            format!("http://127.0.0.1:{port}/probe"),
            format!("http://other.localhost:{port}/probe"),
            same_port,
            control.clone(),
        ] {
            let nav = self.call("Page.navigate", json!({"url":url}), end)?;
            if url == control {
                if nav["errorText"]
                    .as_str()
                    .is_some_and(|e| e.starts_with("net::ERR_CERT_"))
                {
                    return Err(Error::Navigation("certificate"));
                }
                if nav.get("errorText").is_some() {
                    return Err(navigation_error(&nav));
                }
                identifier(&nav["loaderId"])?;
            } else if nav["errorText"] != "net::ERR_PROXY_CONNECTION_FAILED" {
                return Err(Error::Navigation("expected proxy refusal"));
            }
        }
        Ok(())
    }
}

fn lost(msg: &Value, session: &str, primary: &str) -> bool {
    let p = &msg["params"];
    match msg["method"].as_str() {
        Some("Target.detachedFromTarget") => {
            (!session.is_empty() && p["sessionId"] == session)
                || (!primary.is_empty() && p["targetId"] == primary)
        }
        Some("Target.targetCrashed") => p["targetId"] == primary,
        Some("Inspector.detached" | "Inspector.targetCrashed") => {
            msg["sessionId"] == session || msg.get("sessionId").is_none()
        }
        _ => false,
    }
}

// A query on a page with hundreds of cells brings one DOM event per node. The
// session reads the tree only through replies, so these events must not fill
// the bounded queue, which would revoke a healthy browser.
fn unread(msg: &Value) -> bool {
    msg.get("id").is_none()
        && msg["method"]
            .as_str()
            .is_some_and(|m| m.starts_with("DOM."))
}

#[test]
fn only_document_events_skip_the_queue() {
    assert!(unread(&json!({"method":"DOM.setChildNodes","params":{}})));
    for msg in [
        json!({"id":7,"result":{}}),
        json!({"id":7,"method":"DOM.setChildNodes"}),
        json!({"method":"Fetch.requestPaused","params":{}}),
        json!({"method":"Target.attachedToTarget","params":{}}),
        json!({"method":"Network.webSocketCreated","params":{}}),
        json!({"method":"Page.downloadWillBegin","params":{}}),
    ] {
        assert!(!unread(&msg));
    }
}

#[cfg(not(windows))]
fn scripted_session() -> (
    Session,
    mpsc::Receiver<Packet>,
    mpsc::SyncSender<Result<Value>>,
) {
    let (tx, commands) = mpsc::sync_channel(OUTGOING);
    let (reply, rx) = mpsc::sync_channel(INCOMING);
    let session = Session {
        tx,
        rx,
        session: "s".into(),
        primary: "t".into(),
        main: "f".into(),
        id: 0,
        cancelled: Arc::new(AtomicBool::new(false)),
        saw_attachment: true,
        startup_background: None,
        built_in_count: 0,
        pending: None,
        gate: Gate::Idle,
        body_query: None,
        before: None,
        submitted: vec![],
        form: None,
        edits: Default::default(),
        arrived: None,
        blocked: vec![],
        lifecycle: vec![],
        setup: test_setup(),
        blocked_overflow: 0,
        pending_block_replies: BTreeSet::new(),
        loaded: None,
    };
    (session, commands, reply)
}

#[cfg(not(windows))]
fn paused_request(kind: &str, url: &str) -> Value {
    json!({"sessionId":"s","method":"Fetch.requestPaused","params":{
        "requestId":"paused","frameId":"f","resourceType":kind,"request":{"method":"GET","url":url}
    }})
}

#[cfg(not(windows))]
fn cdp_result(id: u64, result: Value) -> Value {
    json!({"id":id,"sessionId":"s","result":result})
}

#[cfg(not(windows))]
fn cdp_error(id: u64) -> Value {
    json!({"id":id,"sessionId":"s","error":{"code":-32602,"message":"Invalid InterceptionId."}})
}

#[cfg(not(windows))]
fn assert_command(commands: &mpsc::Receiver<Packet>, id: u64, method: &str) {
    let bytes = commands.try_recv().unwrap();
    let command = frame(&mut bytes.0.as_slice()).unwrap();
    assert_eq!(command["id"], id);
    assert_eq!(command["method"], method);
}

#[cfg(not(windows))]
#[test]
fn late_block_reply_during_go() {
    let (mut session, commands, reply) = scripted_session();
    let url = session.setup.page(0).unwrap();
    for msg in [
        paused_request("Image", "https://other.test/image"),
        cdp_error(2),
        paused_request("Document", &url),
        cdp_result(1, json!({"frameId":"f","loaderId":"new"})),
        json!({"sessionId":"s","method":"Page.lifecycleEvent","params":{
            "frameId":"f","loaderId":"new","name":"load"
        }}),
        cdp_result(
            4,
            json!({"frameTree":{"frame":{"id":"f","loaderId":"new","url":url}}}),
        ),
    ] {
        reply.send(Ok(msg)).unwrap();
    }
    session.go(0, Ready::Complete).unwrap();
    assert_command(&commands, 1, "Page.navigate");
    assert_command(&commands, 2, "Fetch.failRequest");
    assert_command(&commands, 3, "Fetch.continueRequest");
    assert_eq!(
        session.blocked,
        [Error::Request {
            kind: "image",
            class: OriginClass::Other
        }]
    );
}

#[cfg(not(windows))]
#[test]
fn refusals_for_a_burst_are_queued_before_the_writer_runs() {
    let (mut session, commands, reply) = scripted_session();
    for _ in 1..INCOMING {
        reply
            .try_send(Ok(paused_request("Image", "https://other.test/image")))
            .unwrap();
    }
    reply.try_send(Ok(cdp_result(1, json!({})))).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    session.call("Page.getFrameTree", json!({}), end).unwrap();
    assert_command(&commands, 1, "Page.getFrameTree");
    for id in 2..=INCOMING as u64 {
        assert_command(&commands, id, "Fetch.failRequest");
    }
    assert!(commands.try_recv().is_err());
    assert_eq!(
        session.blocked.len() + session.blocked_overflow,
        INCOMING - 1
    );
}

#[cfg(not(windows))]
#[test]
fn late_block_reply_during_read() {
    let (mut session, commands, reply) = scripted_session();
    let url = session.setup.page(0).unwrap();
    session.loaded = Some((0, "loaded".into()));
    let tree = json!({"frameTree":{"frame":{"id":"f","loaderId":"loaded","url":url}}});
    for msg in [
        cdp_result(1, tree.clone()),
        paused_request("Image", "https://other.test/image"),
        cdp_error(3),
        cdp_result(2, json!({"root":{"nodeId":1}})),
        cdp_result(4, json!({"nodeIds":[2]})),
        cdp_result(
            5,
            json!({"node":{
                "nodeType":1,"nodeName":"DIV","nodeValue":"","backendNodeId":2,"childNodeCount":1,
                "children":[{"nodeType":3,"nodeName":"#text","nodeValue":"Đơn","backendNodeId":3}]
            }}),
        ),
        cdp_result(6, tree),
    ] {
        reply.send(Ok(msg)).unwrap();
    }
    assert_eq!(session.read_text(Target::Css("div")).unwrap(), "Đơn");
    assert_command(&commands, 1, "Page.getFrameTree");
    assert_command(&commands, 2, "DOM.getDocument");
    assert_command(&commands, 3, "Fetch.failRequest");
    assert_eq!(
        session.blocked,
        [Error::Request {
            kind: "image",
            class: OriginClass::Other
        }]
    );
}

#[cfg(not(windows))]
#[test]
fn continue_request_error_remains_fatal() {
    let (mut session, commands, reply) = scripted_session();
    let url = session.setup.page(0).unwrap();
    session.pending = Some(url.clone());
    for msg in [
        paused_request("Document", &url),
        cdp_error(2),
        cdp_result(1, json!({})),
    ] {
        reply.send(Ok(msg)).unwrap();
    }
    let end = Instant::now() + Duration::from_secs(1);
    assert_eq!(
        session.call("Page.navigate", json!({"url":url}), end),
        Err(Error::Protocol)
    );
    assert_command(&commands, 1, "Page.navigate");
    assert_command(&commands, 2, "Fetch.continueRequest");
}

#[cfg(not(windows))]
#[test]
fn awaited_reply_error_remains_fatal() {
    let (mut session, commands, reply) = scripted_session();
    reply.send(Ok(cdp_error(1))).unwrap();
    let end = Instant::now() + Duration::from_secs(1);
    assert_eq!(
        session.call("Page.getFrameTree", json!({}), end),
        Err(Error::Protocol)
    );
    assert_command(&commands, 1, "Page.getFrameTree");
}

#[cfg(not(windows))]
#[test]
fn armed_document_refusal_still_requires_success() {
    for (response, expected) in [
        (cdp_error(1), Error::Protocol),
        (cdp_result(1, json!({})), Error::Changed),
    ] {
        let (mut session, commands, reply) = scripted_session();
        let route = session.setup.origin.route("POST", "/orders").unwrap();
        session.gate = Gate::Armed(route, None);
        reply
            .send(Ok(paused_request("Document", "https://other.test/")))
            .unwrap();
        reply.send(Ok(response)).unwrap();
        let end = Instant::now() + Duration::from_secs(1);
        assert_eq!(session.receive(end), Err(expected.clone()));
        assert_command(&commands, 1, "Fetch.failRequest");
        assert!(session.blocked.is_empty());
        if expected == Error::Protocol {
            assert!(matches!(session.gate, Gate::Refusing(1)));
        } else {
            assert!(matches!(session.gate, Gate::Refused));
        }
    }
}

#[cfg(not(windows))]
#[test]
fn pending_block_reply_bound_keeps_overflow_strict() {
    let (mut session, commands, reply) = scripted_session();
    let image = paused_request("Image", "https://other.test/image");
    let marker = cdp_result(0, json!({}));
    let end = Instant::now() + Duration::from_secs(2);
    for id in 1..=MAX_PENDING_BLOCK_REPLIES as u64 + 1 {
        let mut paused = image.clone();
        paused["params"]["requestId"] = json!(id.to_string());
        reply.send(Ok(paused)).unwrap();
        reply.send(Ok(marker.clone())).unwrap();
        assert_eq!(session.receive(end), Ok(marker.clone()));
        assert_command(&commands, id, "Fetch.failRequest");
    }
    let overflow = session.id;
    assert_eq!(
        session.pending_block_replies.len(),
        MAX_PENDING_BLOCK_REPLIES
    );
    reply.send(Ok(cdp_result(1, json!({})))).unwrap();
    reply.send(Ok(image)).unwrap();
    reply.send(Ok(cdp_error(overflow + 1))).unwrap();
    reply.send(Ok(marker.clone())).unwrap();
    assert_eq!(session.receive(end), Ok(marker));
    assert_command(&commands, overflow + 1, "Fetch.failRequest");
    assert_eq!(
        session.pending_block_replies.len(),
        MAX_PENDING_BLOCK_REPLIES - 1
    );
    reply.send(Ok(cdp_error(overflow))).unwrap();
    assert_eq!(session.receive(end), Err(Error::Protocol));
}

#[cfg(not(windows))]
#[test]
fn loss_with_paused_request_is_terminal() {
    for event in [
        json!({"method":"Target.detachedFromTarget","params":{"sessionId":"s"}}),
        json!({"method":"Target.targetCrashed","params":{"targetId":"t"}}),
        json!({"method":"Inspector.detached","sessionId":"s"}),
        json!({"method":"Inspector.targetCrashed","sessionId":"s"}),
    ] {
        let (mut session, commands, reply) = scripted_session();
        session.blocked = vec![Error::Protocol; 64];
        let end = Instant::now() + Duration::from_secs(1);
        let paused = json!({"method":"Fetch.requestPaused","sessionId":"s","params":{"requestId":"x","request":{"url":"https://other.test/private"}}});
        reply.send(Ok(paused.clone())).unwrap();
        // A full diagnostic buffer still refuses requests and keeps the pipe alive.
        reply
            .send(Ok(json!({"id":2,"sessionId":"s","result":{}})))
            .unwrap();
        assert_eq!(session.receive(end).unwrap()["id"], 2);
        assert_eq!(session.blocked.len(), 64);
        assert_eq!(session.blocked_overflow, 1);
        assert_eq!(
            frame(&mut commands.try_recv().unwrap().0.as_slice()).unwrap()["method"],
            "Fetch.failRequest"
        );
        // No response to failRequest yet. A second paused request queued
        // behind the loss must never receive a continuation.
        reply.send(Ok(event)).unwrap();
        reply.send(Ok(paused)).unwrap();
        assert_eq!(session.receive(end), Err(Error::Navigation("primary lost")));
        assert_eq!(session.go(0, Ready::Complete), Err(Error::Stopped));
        assert!(commands.try_recv().is_err());
    }
}

#[cfg(all(test, windows))]
impl Session {
    // Synthetic controls only. Remove Fetch to isolate script suppression
    // or the process-level proxy from the normal one-shot GET restriction.
    pub fn load_probe(&mut self, scripts: bool) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(10);
        self.call("Fetch.disable", json!({}), end)?;
        if scripts {
            self.call(
                "Emulation.setScriptExecutionDisabled",
                json!({"value":false}),
                end,
            )?;
        }
        self.lifecycle.clear();
        let nav = self.call("Page.navigate", json!({"url":self.setup.page(0)?}), end)?;
        let loader = identifier(&nav["loaderId"])?;
        while !self
            .lifecycle
            .iter()
            .any(|(l, e)| l == loader && e == "load")
        {
            self.receive(end)?;
        }
        Ok(())
    }

    pub fn click_probe(&mut self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        for kind in ["mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({"type":kind,"x":20,"y":20,"button":"left","clickCount":1}),
                end,
            )?;
        }
        Ok(())
    }

    pub fn await_probe_refusal(&mut self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(8);
        while !self.proxy_refused {
            self.receive(end)?;
        }
        Err(Error::Navigation("proxy"))
    }
}

fn navigation_error(nav: &Value) -> Error {
    Error::Navigation(match nav["errorText"].as_str() {
        Some("net::ERR_CONNECTION_RESET") => "reset",
        Some("net::ERR_CONNECTION_CLOSED") => "closed",
        Some("net::ERR_CONNECTION_REFUSED") => "connection refused",
        Some("net::ERR_ABORTED") => "aborted",
        Some("net::ERR_FAILED") => "failed",
        Some("net::ERR_SSL_PROTOCOL_ERROR") => "tls protocol",
        Some("net::ERR_SSL_VERSION_OR_CIPHER_MISMATCH") => "tls version",
        Some("net::ERR_NAME_NOT_RESOLVED") => "dns",
        Some("net::ERR_PROXY_CONNECTION_FAILED") => "proxy",
        Some("net::ERR_EMPTY_RESPONSE") => "empty",
        Some("net::ERR_BLOCKED_BY_CLIENT") => "blocked",
        _ => "navigate error",
    })
}

#[test]
fn reader_cleanup_failure_dominates_pipe_error() {
    for error in [Error::Protocol, Error::Stopped] {
        assert_eq!(after_stop(Err(Error::Cleanup), error), Error::Cleanup);
    }
}

#[cfg(all(test, windows))]
impl Session {
    pub fn change_action(&mut self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(3);
        let form = self.resolve(&Target::Css("form"), end, 0)?;
        self.call(
            "DOM.setAttributeValue",
            json!({"nodeId":form["nodeId"],"name":"action","value":"/changed"}),
            end,
        )?;
        Ok(())
    }
}
