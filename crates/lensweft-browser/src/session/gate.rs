use super::*;
#[derive(Clone)]
pub enum QueryValue {
    Exact(String),
    Plain,
}
pub type Follow = Vec<(String, Vec<(String, QueryValue)>)>;
fn plain(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

fn path_ok(path: &str) -> bool {
    path == "/"
        || path.strip_prefix('/').is_some_and(|tail| {
            tail.split('/')
                .all(|part| !part.is_empty() && !matches!(part, "." | "..") && plain(part))
        })
}

pub(super) fn query_pairs(route: &str) -> Option<(&str, std::collections::BTreeMap<&str, &str>)> {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    if !path_ok(path) {
        return None;
    }
    let mut pairs = std::collections::BTreeMap::new();
    if !query.is_empty() {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=')?;
            if key.is_empty() || !plain(key) || !plain(value) || pairs.insert(key, value).is_some()
            {
                return None;
            }
        }
    }
    Some((path, pairs))
}

pub(super) fn valid_rules(rules: &Follow) -> bool {
    rules.iter().all(|(path, keys)| {
        let mut seen = std::collections::BTreeSet::new();
        path_ok(path)
            && keys.iter().all(|(key, value)| {
                !key.is_empty()
                    && plain(key)
                    && seen.insert(key)
                    && match value {
                        QueryValue::Exact(value) => plain(value),
                        QueryValue::Plain => true,
                    }
            })
    })
}

pub(super) fn permitted(origin: &Origin, url: &str, rules: &Follow) -> bool {
    let Some((path, query)) = url.strip_prefix(&origin.base()).and_then(query_pairs) else {
        return false;
    };
    rules.iter().any(|(route, keys)| {
        path == route
            && query.len() == keys.len()
            && keys.iter().all(|(key, rule)| {
                query.get(key.as_str()).is_some_and(|value| match rule {
                    QueryValue::Exact(expected) => *value == expected,
                    QueryValue::Plain => true,
                })
            })
    })
}

#[test]
fn caller_setup_accepts_only_canonical_loopback_routes() {
    let origin = Origin::fixture("127.0.0.1:1234".parse().unwrap());
    let setup = Setup::new(origin.clone(), vec!["/a.php?id=7&empty=".into()], vec![]).unwrap();
    assert_eq!(
        setup.page(0).unwrap(),
        "http://localhost:1234/a.php?id=7&empty="
    );
    for page in ["//other.test", "/a/../b", "/a?x=1&x=2", "/a?x=%2f", "/a#b"] {
        assert!(Setup::new(origin.clone(), vec![page.into()], vec![]).is_err());
    }
    let rules = vec![(
        "/a".into(),
        vec![
            ("id".into(), QueryValue::Plain),
            ("id".into(), QueryValue::Exact("7".into())),
        ],
    )];
    assert!(Setup::new(origin, vec!["/a".into()], rules).is_err());
    let non_loopback =
        Origin::confirmed("https://site.test:443", "192.0.2.1".parse().unwrap()).unwrap();
    assert!(Setup::new(non_loopback, vec!["/a".into()], vec![]).is_err());
}

#[derive(PartialEq, Eq)]
pub(super) struct Route {
    pub method: &'static str,
    pub url: String,
}

impl Origin {
    pub(super) fn route(&self, method: &'static str, path: &str) -> Result<Route> {
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.contains(['\\', '#'])
            || !path.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err(Error::Navigation("unsafe action"));
        }
        Ok(Route {
            method,
            url: format!("{}{path}", self.base()),
        })
    }
}

pub(super) enum Gate {
    Idle,
    Refusing(u64),
    Refused,
    Armed(Route, Option<Packet>),
    Response(Route, String, u8),
    Redirect(String, u8),
    Loaded(String),
}

impl Gate {
    pub fn acknowledged(&mut self, msg: &Value) -> bool {
        if matches!(self,Self::Refusing(id) if msg["id"]==*id)
            && msg["result"].is_object()
            && msg.get("error").is_none()
        {
            *self = Self::Refused;
            return true;
        }
        false
    }

    // Require both halves of the Fetch exchange. The browser follows the
    // Location, but its next request still needs a matching redirect ID.
    pub fn continuation(
        &mut self,
        p: &Value,
        main: &str,
        origin: &Origin,
        rules: &Follow,
    ) -> Result<Option<Value>> {
        let id = identifier(&p["requestId"])?;
        if p["frameId"] != main || p["resourceType"] != "Document" {
            return Ok(None);
        }
        let request = &p["request"];
        let url = identifier(&request["url"])?;
        if origin.classify(url) != OriginClass::Same || p.get("responseErrorReason").is_some() {
            return Ok(None);
        }
        let redirect = p.get("redirectedRequestId");
        let status = p.get("responseStatusCode");
        let matches = |route: &Route| request["method"] == route.method && url == route.url;
        let (next, response) = match &*self {
            Self::Armed(r, body)
                if matches(r)
                    && (r.method != "GET" || permitted(origin, url, rules))
                    && matches_body(request, body.as_ref())
                    && redirect.is_none()
                    && status.is_none() =>
            {
                (
                    Self::Response(
                        Route {
                            method: r.method,
                            url: url.into(),
                        },
                        id.into(),
                        0,
                    ),
                    false,
                )
            }
            Self::Response(r, expected, hops) if id == expected && matches(r) => {
                if p["responseHeaders"].as_array().is_some_and(|hs| {
                    hs.iter().any(|h| {
                        h["name"]
                            .as_str()
                            .is_some_and(|k| k.eq_ignore_ascii_case("refresh"))
                    })
                }) {
                    return Ok(None);
                }
                let next = match status.and_then(Value::as_u64) {
                    Some(301..=303) if *hops < 2 => Self::Redirect(id.into(), hops + 1),
                    Some(200) => Self::Loaded(url.into()),
                    _ => return Ok(None),
                };
                (next, true)
            }
            Self::Redirect(previous, hops)
                if redirect.and_then(Value::as_str) == Some(previous)
                    && status.is_none()
                    && request["method"] == "GET"
                    && permitted(origin, url, rules) =>
            {
                (
                    Self::Response(
                        Route {
                            method: "GET",
                            url: url.into(),
                        },
                        id.into(),
                        *hops,
                    ),
                    false,
                )
            }
            _ => return Ok(None),
        };
        *self = next;
        Ok(Some(if response {
            json!({"requestId":id})
        } else {
            json!({"requestId":id,"interceptResponse":true})
        }))
    }
}

#[test]
fn form_exchange_is_single_use() {
    let origin = Origin::fixture("127.0.0.1:1234".parse().unwrap());
    let post = json!({"requestId":"a","resourceType":"Document","frameId":"f","request":{"url":"http://localhost:1234/n?t=1","method":"POST","postData":"a=x","headers":{"Content-Type":"application/x-www-form-urlencoded"}}});
    for status in [301, 302, 303, 307, 308] {
        let mut gate = Gate::Armed(
            origin.route("POST", "/n?t=1").unwrap(),
            Some(Packet(b"a=x".to_vec())),
        );
        let allow = |g: &mut Gate, p: &Value| {
            g.continuation(p, "f", &origin, &vec![("/n".into(), vec![])])
                .unwrap()
                .is_some()
        };
        for (key, value) in [
            ("/frameId", "x"),
            ("/request/method", "GET"),
            ("/request/url", "http://localhost:1234/n?t=2"),
        ] {
            let mut bad = post.clone();
            *bad.pointer_mut(key).unwrap() = json!(value);
            assert!(!allow(&mut gate, &bad));
        }
        assert!(allow(&mut gate, &post));
        assert!(!allow(&mut gate, &post));
        let mut response = post.clone();
        response["responseStatusCode"] = json!(status);
        assert_eq!(allow(&mut gate, &response), status <= 303);
        let mut follow = post.clone();
        follow["redirectedRequestId"] = json!("a");
        follow["requestId"] = json!("b");
        assert!(!allow(&mut gate, &follow));
        follow["request"]["method"] = json!("GET");
        follow["request"]["url"] = json!("http://localhost:1235/n");
        assert!(!allow(&mut gate, &follow));
        follow["request"]["url"] = json!("http://localhost:1234/n");
        assert_eq!(allow(&mut gate, &follow), status <= 303);
        assert!(!allow(&mut gate, &follow));
    }
}

// Compare the single binary element Chromium uses for urlencoded forms
// without materializing a second encoded copy of a password.
fn encoded_matches(text: &str, bytes: &[u8]) -> bool {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut input = text.bytes();
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        let quartet = [
            ABC[(a >> 2) as usize],
            ABC[((a & 3) << 4 | b >> 4) as usize],
            if chunk.len() > 1 {
                ABC[((b & 15) << 2 | c >> 6) as usize]
            } else {
                b'='
            },
            if chunk.len() > 2 {
                ABC[(c & 63) as usize]
            } else {
                b'='
            },
        ];
        if !input.by_ref().take(4).eq(quartet) {
            return false;
        }
    }
    input.next().is_none()
}

fn matches_body(request: &Value, expected: Option<&Packet>) -> bool {
    let Some(body) = expected else {
        return request["method"] == "GET";
    };
    if request["method"] == "GET" {
        return request["url"]
            .as_str()
            .and_then(|url| url.split_once('?'))
            .is_some_and(|(_, q)| q.as_bytes() == body.0);
    }
    let Some(headers) = request["headers"].as_object() else {
        return false;
    };
    let mut types = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("content-type"));
    if !types
        .next()
        .is_some_and(|(_, v)| v == "application/x-www-form-urlencoded")
        || types.next().is_some()
    {
        return false;
    }
    if let Some(entries) = request.get("postDataEntries") {
        return one(entries)
            .ok()
            .and_then(|v| v["bytes"].as_str())
            .is_some_and(|s| encoded_matches(s, &body.0));
    }
    request["postData"]
        .as_str()
        .is_some_and(|s| s.as_bytes() == body.0)
}

pub(super) fn erase_body(request: &mut Value) {
    fn erase(value: &mut Value) {
        if let Value::String(s) = value.take() {
            drop(Packet(s.into_bytes()))
        }
    }
    if let Some(v) = request.get_mut("postData") {
        erase(v)
    }
    if let Some(entries) = request
        .get_mut("postDataEntries")
        .and_then(Value::as_array_mut)
    {
        for entry in entries {
            if let Some(v) = entry.get_mut("bytes") {
                erase(v)
            }
        }
    }
}

#[test]
fn body_is_exact() {
    let body = Packet(b"a=x".to_vec());
    let mut request = json!({"method":"POST","headers":{"Content-Type":"application/x-www-form-urlencoded"},"postDataEntries":[{"bytes":"YT14"}]});
    assert!(matches_body(&request, Some(&body)));
    request["postDataEntries"][0]["bytes"] = json!("YT15");
    assert!(!matches_body(&request, Some(&body)));
    erase_body(&mut request);
    assert!(!matches_body(&request, Some(&body)));
}

#[test]
fn only_exact_ack_proves_refusal() {
    let mut gate = Gate::Refusing(3);
    for msg in [
        json!({"id":2,"result":{}}),
        json!({"id":3,"error":{}}),
        json!({"id":3}),
    ] {
        assert!(!gate.acknowledged(&msg))
    }
    assert!(gate.acknowledged(&json!({"id":3,"result":{}})));
    assert!(matches!(gate, Gate::Refused));
}

#[test]
fn only_declared_read_paths_keys_and_values() {
    let o = Origin::fixture("127.0.0.1:1234".parse().unwrap());
    let rules: Follow = vec![(
        "/order".into(),
        vec![
            ("action".into(), QueryValue::Exact("edit".into())),
            ("id".into(), QueryValue::Plain),
        ],
    )];
    let ok = |tail: &str| permitted(&o, &format!("{}{tail}", o.base()), &rules);
    assert!(ok("/order?action=edit&id=7"));
    for s in [
        "/write",
        "/order?delete=7",
        "/order?action=delete&id=7",
        "/order",
        "/order?id=7",
        "/order?action=edit",
        "/order?id=7&id=8",
        "/order?id=7%26x",
    ] {
        assert!(!ok(s))
    }
    for (action, expected) in [("edit", true), ("delete", false)] {
        let route = o
            .route("GET", &format!("/order?action={action}&id=7"))
            .unwrap();
        let mut request = json!({
            "requestId":"current", "frameId":"f", "resourceType":"Document",
            "request":{"method":"GET", "url":route.url}
        });
        let mut first = Gate::Armed(route, None);
        assert_eq!(
            first
                .continuation(&request, "f", &o, &rules)
                .unwrap()
                .is_some(),
            expected
        );
        request["redirectedRequestId"] = json!("previous");
        let mut redirect = Gate::Redirect("previous".into(), 1);
        assert_eq!(
            redirect
                .continuation(&request, "f", &o, &rules)
                .unwrap()
                .is_some(),
            expected
        );
    }
}
