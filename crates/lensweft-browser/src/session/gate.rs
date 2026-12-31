use super::*;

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
    Armed(Route),
    Response(Route, String, u8),
    Redirect(String, u8),
    Loaded(String),
}

impl Gate {
    // Require both halves of the Fetch exchange. The browser follows the
    // Location, but its next request still needs a matching redirect ID.
    pub fn continuation(
        &mut self,
        p: &Value,
        main: &str,
        origin: &Origin,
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
            Self::Armed(r) if matches(r) && redirect.is_none() && status.is_none() => (
                Self::Response(
                    Route {
                        method: r.method,
                        url: url.into(),
                    },
                    id.into(),
                    0,
                ),
                false,
            ),
            Self::Response(r, expected, hops) if id == expected && matches(r) => {
                let next = match status.and_then(Value::as_u64) {
                    Some(301..=303) if *hops < 5 => Self::Redirect(id.into(), hops + 1),
                    Some(200) => Self::Loaded(url.into()),
                    _ => return Ok(None),
                };
                (next, true)
            }
            Self::Redirect(previous, hops)
                if redirect.and_then(Value::as_str) == Some(previous)
                    && status.is_none()
                    && request["method"] == "GET" =>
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
    let post = json!({"requestId":"a","resourceType":"Document","frameId":"f","request":{"url":"http://localhost:1234/n?t=1","method":"POST"}});
    for status in [301, 302, 303, 307, 308] {
        let mut gate = Gate::Armed(origin.route("POST", "/n?t=1").unwrap());
        let allow = |g: &mut Gate, p: &Value| g.continuation(p, "f", &origin).unwrap().is_some();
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
