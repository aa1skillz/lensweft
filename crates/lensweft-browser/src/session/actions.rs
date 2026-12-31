mod entries;
use super::*;

pub(crate) fn attr<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node["attributes"]
        .as_array()?
        .as_chunks::<2>()
        .0
        .iter()
        .find(|p| p[0] == key)?[1]
        .as_str()
}

fn editable(node: &Value, secret: bool) -> Result<()> {
    match (
        identifier(&node["nodeName"])?,
        attr(node, "type").unwrap_or("text"),
        secret,
    ) {
        ("TEXTAREA", _, false)
        | ("INPUT", "text" | "email" | "search", false)
        | ("INPUT", "password", true) => Ok(()),
        _ => Err(Error::WrongControl),
    }
}

fn index(list: &Value, id: u64) -> Result<usize> {
    list.as_array()
        .ok_or(Error::Protocol)?
        .iter()
        .position(|x| *x == id)
        .ok_or(Error::Missing)
}

// A snapshot reports live values, unlike HTML attributes. Never request one
// for password readback.
fn live_value<'a>(snapshot: &'a Value, node: &Value) -> Result<&'a str> {
    let nodes = &one(&snapshot["documents"])?["nodes"];
    let i = index(&nodes["backendNodeId"], positive(&node["backendNodeId"])?)?;
    let key = if node["nodeName"] == "TEXTAREA" {
        "textValue"
    } else {
        "inputValue"
    };
    let slot = index(&nodes[key]["index"], i as u64)?;
    let string = nodes[key]["value"][slot].as_i64().ok_or(Error::Protocol)?;
    // Chromium's snapshot string table represents empty strings with -1.
    if string == -1 {
        return Ok("");
    }
    let string = usize::try_from(string).map_err(|_| Error::Protocol)?;
    snapshot["strings"]
        .get(string)
        .and_then(Value::as_str)
        .ok_or(Error::Protocol)
}

#[test]
fn live_value_handles_empty_snapshot_strings() {
    let node = json!({"backendNodeId": 4, "nodeName": "TEXTAREA"});
    let mut snapshot = json!({
        "documents": [{"nodes": {
            "backendNodeId": [4],
            "textValue": {"index": [0], "value": [-1]}
        }}],
        "strings": ["note"]
    });
    assert_eq!(live_value(&snapshot, &node), Ok(""));
    let slot = &mut snapshot["documents"][0]["nodes"]["textValue"]["value"][0];
    *slot = json!(-2);
    assert_eq!(live_value(&snapshot, &node), Err(Error::Protocol));
    snapshot["documents"][0]["nodes"]["textValue"]["value"][0] = json!(0);
    assert_eq!(live_value(&snapshot, &node), Ok("note"));
}

impl Session {
    fn key(&mut self, key: &str, code: u8, modifiers: u8, end: Instant) -> Result<()> {
        for kind in ["rawKeyDown", "keyUp"] {
            self.call(
                "Input.dispatchKeyEvent",
                json!({"type":kind,"key":key,"windowsVirtualKeyCode":code,"modifiers":modifiers}),
                end,
            )?;
        }
        Ok(())
    }

    fn focus(&mut self, node: &Value, end: Instant) -> Result<()> {
        if ["disabled", "readonly", "hidden", "inert"]
            .iter()
            .any(|k| attr(node, k).is_some())
        {
            return Err(Error::Inactive);
        }
        let id = positive(&node["backendNodeId"])?;
        let key = json!({"backendNodeId":id});
        self.call("DOM.scrollIntoViewIfNeeded", key.clone(), end)
            .map_err(|e| {
                if e == Error::Protocol {
                    Error::Inactive
                } else {
                    e
                }
            })?;
        let snapshot = self.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles":["visibility","opacity"]}),
            end,
        )?;
        let doc = one(&snapshot["documents"])?;
        let nodes = &doc["nodes"];
        let layout = &doc["layout"];
        let mut i = index(&nodes["backendNodeId"], id)?;
        if i == 0 {
            return Err(Error::Inactive);
        }
        let zero_size_ok = node["nodeName"] == "A"
            && attr(node, "href").is_some_and(|href| !href.is_empty())
            && nodes["parentIndex"].as_array().is_some_and(|parents| {
                parents
                    .iter()
                    .enumerate()
                    .skip(i + 1)
                    .any(|(child, parent)| {
                        parent.as_u64() == Some(i as u64) && nodes["nodeType"][child] == 1
                    })
            });
        while i > 0 {
            if let Ok(row) = index(&layout["nodeIndex"], i as u64) {
                if nodes["backendNodeId"][i] == id
                    && ![2, 3].into_iter().all(|k: usize| {
                        layout["bounds"][row][k]
                            .as_f64()
                            .is_some_and(|n| n > 0. || (zero_size_ok && n == 0.))
                    })
                {
                    return Err(Error::Inactive);
                }
                let style = &layout["styles"][row];
                let get = |n: usize| {
                    snapshot["strings"]
                        .get(style[n].as_u64()? as usize)?
                        .as_str()
                };
                if get(0) != Some("visible")
                    || !get(1)
                        .and_then(|s| s.parse::<f32>().ok())
                        .is_some_and(|x| x > 0.)
                {
                    return Err(Error::Inactive);
                }
            } else if nodes["backendNodeId"][i] == id {
                return Err(Error::Inactive);
            }
            let Some(parent) = nodes["parentIndex"][i].as_u64() else {
                break;
            };
            if parent >= i as u64 {
                return Err(Error::Protocol);
            }
            i = parent as usize;
        }
        self.call(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled":true}),
            end,
        )?;
        self.call("DOM.focus", key, end)?;
        let focused = self.resolve(&Target::Css(":focus"), end, 0)?;
        if focused["backendNodeId"] != id {
            return Err(Error::Inactive);
        }
        Ok(())
    }

    #[cfg(all(windows, feature = "live-note"))]
    pub fn read_editor(&mut self, target: Target) -> Result<String> {
        let end = Instant::now() + Duration::from_secs(5);
        let node = self.resolve(&target, end, 0)?;
        if node["nodeName"] != "TEXTAREA" {
            return Err(Error::WrongControl);
        }
        editable(&node, false)?;
        let snapshot = self.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles":[]}),
            end,
        )?;
        self.verify_document(end)?;
        Ok(live_value(&snapshot, &node)?.to_owned())
    }

    pub fn fill(&mut self, target: Target, text: &str) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        let node = self.resolve(&target, end, 0)?;
        editable(&node, false)?;
        self.remember_form(&node, end)?;
        self.focus(&node, end)?;
        self.key("a", 65, 2, end)?;
        if text.is_empty() {
            self.key("Backspace", 8, 0, end)?;
        } else {
            self.call("Input.insertText", json!({"text":text}), end)?;
        }
        let snapshot = self.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles":[]}),
            end,
        )?;
        if live_value(&snapshot, &node).map_err(|_| Error::Readback)? != text {
            return Err(Error::Readback);
        }
        self.edits
            .insert(positive(&node["backendNodeId"])?, text.into());
        self.verify_document(end)
    }

    #[cfg(test)]
    pub fn choose(&mut self, target: Target, option: &str) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        let node = self.resolve(&target, end, -1)?;
        if node["nodeName"] != "SELECT" || attr(&node, "multiple").is_some() {
            return Err(Error::WrongControl);
        }
        let options = children(&node)?;
        if options.len() > 64
            || options.iter().any(|n| {
                n["nodeName"] != "OPTION"
                    || attr(n, "disabled").is_some()
                    || attr(n, "hidden").is_some()
            })
        {
            return Err(Error::Inactive);
        }
        let matches: Vec<_> = options
            .iter()
            .enumerate()
            .filter(|(_, o)| attr(o, "value") == Some(option))
            .map(|(i, _)| i)
            .collect();
        let chosen = match matches.as_slice() {
            [] => return Err(Error::Missing),
            [i] => *i,
            _ => return Err(Error::Ambiguous(matches.len())),
        };
        self.remember_form(&node, end)?;
        self.focus(&node, end)?;
        self.key("Home", 36, 0, end)?;
        for _ in 0..chosen {
            self.key("ArrowDown", 40, 0, end)?;
        }
        let snapshot = self.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles":[]}),
            end,
        )?;
        let nodes = &one(&snapshot["documents"])?["nodes"];
        let i = index(
            &nodes["backendNodeId"],
            positive(&options[chosen]["backendNodeId"])?,
        )?;
        index(&nodes["optionSelected"]["index"], i as u64).map_err(|_| Error::Readback)?;
        self.edits
            .insert(positive(&node["backendNodeId"])?, option.into());
        self.verify_document(end)
    }
}

#[test]
fn field_decisions() {
    let node = json!({"backendNodeId":8,"nodeName":"INPUT","attributes":["type","password"]});
    assert_eq!(editable(&node, false), Err(Error::WrongControl));
    assert!(editable(&node, true).is_ok());
    let snapshot = json!({"strings":["current"],"documents":[{"nodes":{"backendNodeId":[8],"inputValue":{"index":[0],"value":[0]}}}]});
    assert!(
        live_value(&snapshot, &json!({"backendNodeId":8,"nodeName":"INPUT"})).unwrap() == "current"
    );
}

// Neither the caller's owned bytes nor a queued command survive disposal.
fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: exclusive access to each live byte until this drop returns.
        unsafe { std::ptr::write_volatile(byte, 0) }
    }
}

pub(crate) struct Packet(pub Vec<u8>);
impl Drop for Packet {
    fn drop(&mut self) {
        wipe(&mut self.0)
    }
}
pub struct Secret(Vec<u8>);
impl Secret {
    #[cfg(test)]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    #[cfg(all(windows, feature = "live-note"))]
    pub fn from_wide(units: &[u16]) -> Result<Self> {
        let mut secret = Self(Vec::with_capacity(4096));
        for unit in char::decode_utf16(units.iter().copied()) {
            let ch = unit.map_err(|_| Error::WrongControl)?;
            let mut bytes = [0; 4];
            let needed = ch.encode_utf8(&mut bytes).len();
            let fits = secret.0.len() + needed <= 4096;
            if fits {
                secret.0.extend_from_slice(&bytes[..needed]);
            }
            wipe(&mut bytes);
            if !fits {
                return Err(Error::Limit);
            }
        }
        Ok(secret)
    }
}
impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0)
    }
}

#[derive(Debug, PartialEq)]
pub enum Effect {
    Ended { effect: Box<Effect>, cleanup: Error },
    Done,
    NotDone(Error),
    Unknown,
}
#[derive(Debug, PartialEq)]
pub enum Login {
    UnknownWithCleanup(Error),
    SignedIn,
    Refused,
    Unknown,
}

#[cfg(any(windows, feature = "live-note"))]
pub use gate::QueryValue;

pub struct Check<'a> {
    pub page: usize,
    pub target: Target<'a>,
    pub expected: Option<&'a str>,
}

pub(super) struct StoredCheck {
    page: usize,
    name: String,
    role: Option<String>,
    expected: String,
}
impl StoredCheck {
    fn get(&self) -> Check<'_> {
        let target = match &self.role {
            Some(role) => Target::Role(role, &self.name),
            None => Target::Css(&self.name),
        };
        Check {
            page: self.page,
            target,
            expected: Some(&self.expected),
        }
    }
}

fn containing_form<'a>(
    n: &'a Value,
    id: u64,
    form: Option<&'a Value>,
) -> Result<Option<&'a Value>> {
    let form = if n["nodeName"] == "FORM" {
        Some(n)
    } else {
        form
    };
    if n["backendNodeId"] == id {
        return Ok(form);
    }
    for child in children(n)? {
        if let Some(f) = containing_form(child, id, form)? {
            return Ok(Some(f));
        }
    }
    Ok(None)
}

// Ignore frontend node IDs reassigned on DOM.getDocument.
fn normalize(n: &mut Value) {
    if let Some(o) = n.as_object_mut() {
        // Ignore browser-created shadow trees and dynamic control state.
        o.retain(|key, _| {
            matches!(
                key.as_str(),
                "nodeName"
                    | "backendNodeId"
                    | "attributes"
                    | "childNodeCount"
                    | "children"
                    | "nodeValue"
            )
        });
    }
    if let Some(children) = n.get_mut("children").and_then(Value::as_array_mut) {
        for child in children {
            normalize(child)
        }
    }
}

impl Session {
    fn form_for(&mut self, node: &Value, end: Instant) -> Result<Option<Value>> {
        if attr(node, "form").is_some() {
            return Err(Error::WrongControl);
        }
        let doc = self.call("DOM.getDocument", json!({"depth":-1}), end)?;
        entries::validate(&doc["root"])?;
        let mut form =
            containing_form(&doc["root"], positive(&node["backendNodeId"])?, None)?.cloned();
        if let Some(f) = &mut form {
            normalize(f)
        }
        Ok(form)
    }
    fn remember_form(&mut self, node: &Value, end: Instant) -> Result<()> {
        let form = self.form_for(node, end)?;
        if self.form.is_some() && self.form != form {
            return Err(Error::Changed);
        }
        self.form = form;
        Ok(())
    }
    fn destination(&mut self, node: &Value, end: Instant) -> Result<Route> {
        if attr(node, "target").is_some() {
            return Err(Error::WrongControl);
        }
        if node["nodeName"] == "A" {
            return self
                .setup
                .origin
                .route("GET", attr(node, "href").ok_or(Error::WrongControl)?);
        }
        if !(node["nodeName"] == "BUTTON" && attr(node, "type").unwrap_or("submit") == "submit"
            || node["nodeName"] == "INPUT" && attr(node, "type") == Some("submit"))
            || ["formmethod", "formtarget", "formenctype"]
                .iter()
                .any(|a| attr(node, a).is_some())
        {
            return Err(Error::WrongControl);
        }
        self.remember_form(node, end)?;
        let form = self.form.as_ref().ok_or(Error::WrongControl)?;
        if attr(form, "target").is_some() {
            return Err(Error::WrongControl);
        }
        let method = match attr(form, "method").unwrap_or("get") {
            "get" | "GET" => "GET",
            "post" | "POST" => "POST",
            _ => return Err(Error::WrongControl),
        };
        let action = attr(node, "formaction");
        if action.is_some() && (method != "POST" || self.setup.posts.is_none()) {
            return Err(Error::WrongControl);
        }
        let action = action
            .or_else(|| attr(form, "action"))
            .ok_or(Error::WrongControl)?;
        let route = self.setup.origin.route(method, action)?;
        if method == "POST" && self.setup.posts.is_some() {
            let document = self.call("DOM.getDocument", json!({"depth":0}), end)?;
            let base = identifier(&document["root"]["baseURL"])?;
            // A root-relative action resolves against the document base, which
            // a <base href> can set independently of the frame URL.
            if self.setup.origin.classify(base) != OriginClass::Same {
                return Err(Error::WrongControl);
            }
        }
        if method == "POST" && self.submitted.contains(&route.url) {
            return Err(Error::Changed);
        }
        Ok(route)
    }
    fn insert_secret(&mut self, secret: Secret, end: Instant) -> Result<()> {
        let text = std::str::from_utf8(&secret.0).map_err(|_| Error::WrongControl)?;
        if text.len() > 4096 || text.is_empty() {
            return Err(Error::Limit);
        }
        self.id += 1;
        let mut packet = Packet(Vec::with_capacity(
            256 + self.session.len() * 6 + text.len() * 6,
        ));
        packet.0.extend_from_slice(
            format!(
                r#"{{"id":{},"method":"Input.insertText","sessionId":{},"params":{{"text":"#,
                self.id,
                json!(self.session)
            )
            .as_bytes(),
        );
        serde_json::to_writer(&mut packet.0, text).map_err(|_| Error::Protocol)?;
        packet.0.extend_from_slice(b"}}\0");
        if self.cancelled.load(Ordering::Acquire) || Instant::now() >= end {
            return Err(Error::Stopped);
        }
        self.tx.try_send(packet).map_err(|_| Error::Protocol)?;
        self.reply(self.id, end).map(drop)
    }
    fn terminate(&mut self) -> Result<()> {
        self.gate = Gate::Idle;
        self.cancelled.store(true, Ordering::Release);
        #[cfg(windows)]
        return self.stop.stop();
        #[cfg(not(windows))]
        Ok(())
    }
    pub fn sign_in(
        &mut self,
        user: (Target, &str),
        password: Target,
        button: Target,
        secret: Secret,
        proof: (usize, Target, Target),
        intent: impl FnOnce() -> Result<()>,
    ) -> Login {
        let end = Instant::now() + Duration::from_secs(12);
        let prepare = || -> Result<(u64, Packet)> {
            let username = self.resolve(&user.0, end, 0)?;
            editable(&username, false)?;
            self.remember_form(&username, end)?;
            if self.form.is_none() {
                return Err(Error::WrongControl);
            }
            let node = self.resolve(&password, end, 0)?;
            editable(&node, true)?;
            self.remember_form(&node, end)?;
            if self.resolve(&Target::Css("input[type=password i]"), end, 0)?["backendNodeId"]
                != node["backendNodeId"]
            {
                return Err(Error::WrongControl);
            }
            let submit = self.resolve(&button, end, 0)?;
            let submit_id = positive(&submit["backendNodeId"])?;
            let route = self.destination(&submit, end)?;
            self.setup.check_post(&route, true)?;
            self.focus(&submit, end)?;
            self.fill(user.0, user.1)?;
            let body = self.entries(
                &submit,
                Some((positive(&node["backendNodeId"])?, &secret)),
                end,
            )?;
            self.focus(&node, end)?;
            self.key("a", 65, 2, end)?;
            #[cfg(all(test, windows))]
            if self.swap_before_secret {
                self.call(
                    "DOM.focus",
                    json!({"backendNodeId":username["backendNodeId"]}),
                    end,
                )?;
            }
            self.verify_document(end)?;
            let focused = self.resolve(&Target::Css(":focus"), end, 0)?;
            if focused["backendNodeId"] != node["backendNodeId"] {
                return Err(Error::Changed);
            }
            editable(&focused, true)?;
            self.remember_form(&focused, end)?;
            self.insert_secret(secret, end)?;
            Ok((submit_id, body))
        };
        if let Ok((submit_id, body)) =
            prepare().inspect_err(|e| eprintln!("sign-in preparation {e}"))
        {
            let check = Check {
                page: proof.0,
                target: proof.1,
                expected: None,
            };
            let submit = || -> Result<bool> {
                // Visibility was checked before filling the password. Avoid a
                // snapshot of the populated secret field.
                self.call("DOM.focus", json!({"backendNodeId": submit_id}), end)?;
                let node = self.resolve(&Target::Css(":focus"), end, 0)?;
                if node["backendNodeId"] != submit_id {
                    return Err(Error::Inactive);
                }
                self.submit(node, |_| intent(), check, end, Some((proof.2, body)))
            };
            match submit() {
                Ok(true) => return Login::SignedIn,
                Ok(false) => return Login::Refused,
                Err(e) => eprintln!("sign-in submission {e}"),
            }
        }
        match self.terminate() {
            Ok(()) => Login::Unknown,
            Err(e) => Login::UnknownWithCleanup(e),
        }
    }
    // Read the before-state BEFORE opening the editor. The same owned
    // check is consumed by the next set, even on refusal.
    pub fn begin_set(&mut self, check: Check<'_>) -> Result<String> {
        self.before = None;
        let mark = check
            .expected
            .filter(|m| !m.is_empty())
            .ok_or(Error::WrongControl)?;
        self.go(check.page, Ready::Complete)?;
        let before = self.read_text(check.target)?;
        if before.contains(mark) {
            return Err(Error::AlreadyThere);
        }
        let (name, role) = match check.target {
            Target::Css(css) => (css, None),
            Target::Role(role, name) => (name, Some(role.into())),
        };
        self.before = Some(StoredCheck {
            page: check.page,
            name: name.into(),
            role,
            expected: mark.into(),
        });
        Ok(before)
    }
    /// Only idempotent assignments. A browser transport retry must leave the same state.
    pub fn press_set(
        &mut self,
        target: Target,
        intent: impl FnOnce() -> Result<()>,
        timeout: Duration,
    ) -> Effect {
        let Some(check) = self.before.take() else {
            return Effect::NotDone(Error::WrongControl);
        };
        self.dispatch(target, None, |_| intent(), check.get(), timeout)
    }
    pub fn press(
        &mut self,
        target: Target,
        intent: impl FnOnce() -> Result<()>,
        check: Check,
        timeout: Duration,
    ) -> Effect {
        if check.expected.is_some() {
            return Effect::NotDone(Error::WrongControl);
        }
        self.dispatch(target, None, |_| intent(), check, timeout)
    }
    #[cfg(all(windows, feature = "live-note"))]
    pub(crate) fn press_link(
        &mut self,
        target: Target,
        href: &str,
        check: Check,
        timeout: Duration,
    ) -> Effect {
        if check.expected.is_some() {
            return Effect::NotDone(Error::WrongControl);
        }
        self.dispatch(target, Some(href), |_| Ok(()), check, timeout)
    }

    fn dispatch(
        &mut self,
        target: Target,
        href: Option<&str>,
        intent: impl FnOnce(&mut Self) -> Result<()>,
        check: Check,
        timeout: Duration,
    ) -> Effect {
        let end = Instant::now() + timeout.min(Duration::from_secs(30));
        let result = self.resolve(&target, end, 0).and_then(|node| {
            if href.is_some_and(|href| node["nodeName"] != "A" || attr(&node, "href") != Some(href))
            {
                return Err(Error::WrongControl);
            }
            self.focus(&node, end)?;
            self.submit(node, intent, check, end, None)
        });
        if let Err(e) = &result {
            let stage = match self.gate {
                Gate::Idle => "preflight",
                Gate::Refusing(_) | Gate::Refused => "refusal",
                Gate::Armed(..) => "armed",
                Gate::Response(..) => "response",
                Gate::Redirect(..) => "redirect",
                Gate::Loaded(_) => "load or verification",
            };
            eprintln!("press {stage} {e}");
        }
        match result {
            Ok(true) => Effect::Done,
            Err(e) if matches!(self.gate, Gate::Idle) => Effect::NotDone(e),
            other => {
                let effect = match other {
                    Err(e) if matches!(self.gate, Gate::Refused) => Effect::NotDone(e),
                    _ => Effect::Unknown,
                };
                match self.terminate() {
                    Ok(()) => effect,
                    Err(cleanup) => Effect::Ended {
                        effect: Box::new(effect),
                        cleanup,
                    },
                }
            }
        }
    }
    fn submit(
        &mut self,
        node: Value,
        intent: impl FnOnce(&mut Self) -> Result<()>,
        check: Check,
        end: Instant,
        login: Option<(Target, Packet)>,
    ) -> Result<bool> {
        let mut route = self.destination(&node, end)?;
        if (route.method == "POST") != (login.is_some() || check.expected.is_some()) {
            return Err(Error::WrongControl);
        }
        if route.method == "POST" {
            self.setup.check_post(&route, login.is_some())?;
        }
        let live_save = route.method == "POST" && login.is_none() && self.setup.save_form.is_some();
        let (refused, body) = match login {
            Some((target, body)) => (Some(target), Some(body)),
            None if node["nodeName"] == "A" => (None, None),
            None => (None, Some(self.entries(&node, None, end)?)),
        };
        if live_save {
            entries::check_save(
                &node,
                body.as_ref().ok_or(Error::WrongControl)?,
                self.setup.save_form.as_ref().ok_or(Error::WrongControl)?,
            )?;
        }
        if route.method == "GET" {
            if let Some(body) = &body {
                if let Some(query) = route.url.find('?') {
                    route.url.truncate(query);
                }
                route.url.push('?');
                route
                    .url
                    .push_str(std::str::from_utf8(&body.0).map_err(|_| Error::Protocol)?);
            }
            if !gate::permitted(&self.setup.origin, &route.url, &self.setup.follow) {
                return Err(Error::WrongControl);
            }
        }
        self.verify_document(end)?;
        if Instant::now() >= end {
            return Err(Error::Timeout);
        }
        self.arrived = None;
        self.lifecycle.clear();
        intent(self)?;
        if route.method == "POST" {
            self.submitted.push(route.url.clone());
        }
        self.gate = Gate::Armed(route, body);
        self.loaded = None;
        self.call(
            "Input.dispatchKeyEvent",
            json!({"type":"keyDown","key":"Enter","code":"Enter","windowsVirtualKeyCode":13,"text":"\r"}),
            end,
        )?;
        self.call(
            "Input.dispatchKeyEvent",
            json!({"type":"keyUp","key":"Enter","code":"Enter","windowsVirtualKeyCode":13}),
            end,
        )?;
        loop {
            if let (Gate::Loaded(url), Some((current, loader))) = (&self.gate, &self.arrived) {
                if url == current
                    && ["load", "frameStoppedLoading"].iter().all(|event| {
                        self.lifecycle
                            .iter()
                            .any(|(l, e)| l == loader && e == event)
                    })
                {
                    break;
                }
            }
            self.receive(end)?;
        }
        let doc = self.call("DOM.getDocument", json!({"depth":0}), end)?;
        let refresh = self.call(
            "DOM.querySelectorAll",
            json!({"nodeId":doc["root"]["nodeId"],"selector":"meta[http-equiv=refresh i]"}),
            end,
        )?;
        if !refresh["nodeIds"]
            .as_array()
            .ok_or(Error::Protocol)?
            .is_empty()
        {
            return Err(Error::Changed);
        }
        self.navigate_until(
            check.page,
            self.setup.page(check.page)?,
            Ready::Complete,
            end,
        )?;
        let verified = match self.resolve(&check.target, end, -1) {
            Ok(n) => check
                .expected
                .is_none_or(|s| text(&n).is_ok_and(|t| t == s && t.matches(s).count() == 1)),
            Err(Error::Missing) if refused.is_some() => false,
            Err(e) => return Err(e),
        };
        if let Some(negative) = refused {
            match (verified, self.resolve(&negative, end, 0)) {
                (true, Err(Error::Missing)) | (false, Ok(_)) => {}
                _ => return Err(Error::Readback),
            }
        } else if !verified {
            return Err(Error::Readback);
        }
        self.gate = Gate::Idle;
        Ok(verified)
    }
}

#[cfg(all(test, windows))]
impl Session {
    pub fn swap_in_intent(&mut self, focus: bool, intent: impl FnOnce() -> Result<()>) -> Effect {
        let check = self.before.take().unwrap();
        self.dispatch(
            Target::Css("[name=modify]"),
            None,
            |s| {
                intent()?;
                let end = Instant::now() + Duration::from_secs(3);
                if focus {
                    let n = s.resolve(&Target::Css("[name=cancel]"), end, 0)?;
                    s.call(
                        "DOM.focus",
                        json!({"backendNodeId":n["backendNodeId"]}),
                        end,
                    )?;
                } else {
                    let n = s.resolve(&Target::Css("[name=token]"), end, 0)?;
                    s.call(
                        "DOM.setAttributeValue",
                        json!({"nodeId":n["nodeId"],"name":"value","value":"changed"}),
                        end,
                    )?;
                }
                Ok(())
            },
            check.get(),
            Duration::from_secs(6),
        )
    }
}
