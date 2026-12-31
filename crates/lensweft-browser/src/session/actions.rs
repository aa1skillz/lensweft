use super::*;

fn attr<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node["attributes"]
        .as_array()?
        .chunks_exact(2)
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
    let string = nodes[key]["value"][slot].as_u64().ok_or(Error::Protocol)?;
    snapshot["strings"]
        .get(string as usize)
        .and_then(Value::as_str)
        .ok_or(Error::Protocol)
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
        loop {
            if let Ok(row) = index(&layout["nodeIndex"], i as u64) {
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
        self.call("DOM.focus", key, end)?;
        let focused = self.resolve(&Target::Css(":focus"), end, 0)?;
        if focused["backendNodeId"] != id {
            return Err(Error::Inactive);
        }
        Ok(())
    }

    pub fn fill(&mut self, target: Target, text: &str) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(5);
        let node = self.resolve(&target, end, 0)?;
        editable(&node, false)?;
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
        if live_value(&snapshot, &node)? != text {
            return Err(Error::Readback);
        }
        self.verify_document(end)
    }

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
