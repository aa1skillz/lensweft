//! Owner-confirmed, single-intent note probe. Browser data never enters diagnostics.
use crate::{
    origin::Origin,
    session::{actions::QueryValue, gate::query_pairs, SaveForm},
    Error, Result,
};
use serde_json::{Map, Value};
use std::{io::Read, net::Ipv4Addr};

#[cfg(windows)]
pub(crate) mod run;
#[cfg(windows)]
pub use run::main;

#[cfg(windows)]
use {
    crate::session::Setup,
    std::{fs::File, path::Path},
};

const PLAN_LIMIT: u64 = 64 * 1024;
const BAD_PLAN: Error = Error::Navigation("invalid plan");
const BAD_CONFIRMATION: Error = Error::Navigation("confirmation refused");

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) struct Plan {
    server: String,
    address: Ipv4Addr,
    user: String,
    pages: Vec<String>,
    posts: [String; 2],
    save_form: SaveForm,
    rules: Vec<(String, Vec<(String, QueryValue)>)>,
    order: String,
    order_text: String,
    selectors: Selectors,
    signed_in: String,
    refused: String,
}

#[cfg_attr(not(windows), allow(dead_code))]
struct Selectors {
    user: String,
    secret_input: String,
    sign_in: String,
    signed_in: String,
    refused: String,
    list: String,
    open_order: String,
    open_note: String,
    order: String,
    note: String,
    edit: String,
    editor: String,
    save: String,
}

// Visit containers while reading them so a key can be rejected before insertion.
// Let serde_json decode every string and scalar, including escaped key names.
fn unique_json(mut input: &[u8]) -> Option<Value> {
    fn peek(input: &mut &[u8]) -> Option<u8> {
        while matches!(input.first(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            *input = &input[1..];
        }
        input.first().copied()
    }

    fn scalar<T>(
        input: &mut &[u8],
        mut read: impl FnMut(&[u8]) -> Option<(T, usize)>,
    ) -> Option<T> {
        let (value, len) = read(input)?;
        *input = &input[len..];
        Some(value)
    }

    fn visit(input: &mut &[u8], depth: u8) -> Option<Value> {
        if depth == 128 {
            return None;
        }
        let end = match peek(input)? {
            b'{' => b'}',
            b'[' => b']',
            _ => {
                return scalar(input, |bytes| {
                    let mut values =
                        serde_json::Deserializer::from_slice(bytes).into_iter::<Value>();
                    let value = values.next()?.ok()?;
                    Some((value, values.byte_offset()))
                })
            }
        };
        *input = &input[1..];
        let mut fields = Map::new();
        let mut items = Vec::new();
        if peek(input)? != end {
            loop {
                if end == b'}' {
                    if peek(input)? != b'"' {
                        return None;
                    }
                    let key = scalar(input, |bytes| {
                        let mut keys =
                            serde_json::Deserializer::from_slice(bytes).into_iter::<String>();
                        let key = keys.next()?.ok()?;
                        Some((key, keys.byte_offset()))
                    })?;
                    if fields.contains_key(&key) || peek(input)? != b':' {
                        return None;
                    }
                    *input = &input[1..];
                    fields.insert(key, visit(input, depth + 1)?);
                } else {
                    items.push(visit(input, depth + 1)?);
                }
                match peek(input)? {
                    b',' => *input = &input[1..],
                    byte if byte == end => break,
                    _ => return None,
                }
            }
        }
        *input = &input[1..];
        Some(if end == b'}' {
            Value::Object(fields)
        } else {
            Value::Array(items)
        })
    }

    let value = visit(&mut input, 0)?;
    peek(&mut input).is_none().then_some(value)
}

fn object(value: Value) -> Result<Map<String, Value>> {
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(BAD_PLAN),
    }
}

fn string(value: Option<Value>) -> Result<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() && !s.chars().any(char::is_control) => Ok(s),
        _ => Err(BAD_PLAN),
    }
}

fn password_like(name: &str) -> bool {
    name.to_ascii_lowercase().contains("password")
}

fn save_name(name: String) -> Result<String> {
    if name.is_empty() || name.chars().any(char::is_control) || password_like(&name) {
        return Err(BAD_PLAN);
    }
    Ok(name)
}

fn private_address(address: Ipv4Addr) -> bool {
    matches!(
        address.octets(),
        [10, ..] | [172, 16..=31, ..] | [192, 168, ..] | [100, 64..=127, ..]
    )
}

impl Plan {
    #[cfg(windows)]
    fn load(path: &Path) -> Result<Self> {
        Self::parse(File::open(path).map_err(|_| BAD_PLAN)?)
    }

    fn parse(input: impl Read) -> Result<Self> {
        let mut data = Vec::new();
        input
            .take(PLAN_LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|_| BAD_PLAN)?;
        if data.len() as u64 > PLAN_LIMIT {
            return Err(BAD_PLAN);
        }
        let mut plan = object(unique_json(&data).ok_or(BAD_PLAN)?)?;
        let server = string(plan.remove("origin"))?;
        let address = string(plan.remove("pinned_address"))?
            .parse()
            .map_err(|_| BAD_PLAN)?;
        let user = string(plan.remove("user"))?;
        let order = string(plan.remove("order_id"))?;
        let order_text = string(plan.remove("order_text"))?;
        let signed_in = string(plan.remove("signed_in_text"))?;
        let refused = string(plan.remove("refused_text"))?;
        let Some(Value::Array(pages)) = plan.remove("pages") else {
            return Err(BAD_PLAN);
        };
        let pages = pages
            .into_iter()
            .map(|page| string(Some(page)))
            .collect::<Result<Vec<_>>>()?;
        // Sign-in, list, order card, independently readable note, and editor.
        if pages.len() != 5 || !order.bytes().all(|b| b.is_ascii_digit()) || order.len() > 32 {
            return Err(BAD_PLAN);
        }
        let mut post_map = object(plan.remove("posts").ok_or(BAD_PLAN)?)?;
        let posts = [
            string(post_map.remove("sign_in"))?,
            string(post_map.remove("save"))?,
        ];
        if !post_map.is_empty() || posts.iter().any(|route| query_pairs(route).is_none()) {
            return Err(BAD_PLAN);
        }
        let order_field = save_name(string(plan.remove("order_field"))?)?;
        let is_order_key = |key: &str| key == "id" || key == order_field;
        let mut order_paths = Vec::new();
        for (index, route) in pages[2..].iter().chain([&posts[1]]).enumerate() {
            let (path, query) = query_pairs(route).ok_or(BAD_PLAN)?;
            if (index < 2 && query.get("id") != Some(&order.as_str()))
                || (index == 0 && query.get("save_lastsearch_values") != Some(&"1"))
                || query
                    .iter()
                    .any(|(key, value)| is_order_key(key) && *value != order)
            {
                return Err(BAD_PLAN);
            }
            order_paths.push(path);
        }
        let mut save_fields = object(plan.remove("save_fields").ok_or(BAD_PLAN)?)?
            .into_iter()
            .map(|(name, value)| {
                let name = save_name(name)?;
                match value {
                    Value::String(value) if !value.chars().any(char::is_control) => {
                        Ok((name, value))
                    }
                    _ => Err(BAD_PLAN),
                }
            })
            .collect::<Result<std::collections::BTreeMap<_, _>>>()?;
        if save_fields.len() > 8 || save_fields.contains_key(&order_field) {
            return Err(BAD_PLAN);
        }
        save_fields.insert(order_field.clone(), order.clone());
        let save_form = (save_fields, save_name(string(plan.remove("save_submit"))?)?);
        let Some(Value::Array(rules)) = plan.remove("read_rules") else {
            return Err(BAD_PLAN);
        };
        let rules = rules
            .into_iter()
            .map(|rule| {
                let mut rule = object(rule)?;
                let path = string(rule.remove("path"))?;
                let keys = object(rule.remove("query").ok_or(BAD_PLAN)?)?
                    .into_iter()
                    .map(|(key, value)| {
                        let value = match value {
                            Value::Null => QueryValue::Plain,
                            Value::String(s) => QueryValue::Exact(s),
                            _ => return Err(BAD_PLAN),
                        };
                        if password_like(&key)
                            || (order_paths.contains(&path.as_str())
                                && is_order_key(&key)
                                && !matches!(&value, QueryValue::Exact(id) if id == &order))
                        {
                            return Err(BAD_PLAN);
                        }
                        Ok((key, value))
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !rule.is_empty() {
                    return Err(BAD_PLAN);
                }
                Ok((path, keys))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut selectors = object(plan.remove("selectors").ok_or(BAD_PLAN)?)?;
        let target = Selectors {
            user: string(selectors.remove("user"))?,
            secret_input: string(selectors.remove("secret_input"))?,
            sign_in: string(selectors.remove("sign_in"))?,
            signed_in: string(selectors.remove("signed_in"))?,
            refused: string(selectors.remove("refused"))?,
            list: string(selectors.remove("list"))?,
            open_order: string(selectors.remove("open_order"))?,
            open_note: string(selectors.remove("open_note"))?,
            order: string(selectors.remove("order"))?,
            note: string(selectors.remove("note"))?,
            edit: string(selectors.remove("edit"))?,
            editor: string(selectors.remove("editor"))?,
            save: string(selectors.remove("save"))?,
        };
        if !plan.is_empty()
            || !selectors.is_empty()
            || signed_in == refused
            || !private_address(address)
        {
            return Err(BAD_PLAN);
        }
        Origin::confirmed(&server, address).map_err(|_| BAD_PLAN)?;
        Ok(Self {
            server,
            address,
            user,
            pages,
            posts,
            save_form,
            rules,
            order,
            order_text,
            selectors: target,
            signed_in,
            refused,
        })
    }

    fn confirm(&self, typed: &str) -> Result<Confirmed> {
        self.check_name(typed)?;
        Ok(Confirmed(Origin::confirmed(&self.server, self.address)?))
    }

    fn check_name(&self, typed: &str) -> Result<()> {
        let host = self
            .server
            .strip_prefix("https://")
            .and_then(|s| s.split_once(':'))
            .ok_or(BAD_PLAN)?
            .0;
        if typed != host {
            return Err(BAD_CONFIRMATION);
        }
        Ok(())
    }

    #[cfg(all(test, windows))]
    fn confirm_fixture(&self, typed: &str, origin: Origin) -> Result<Confirmed> {
        self.check_name(typed)?;
        if !origin.is_loopback() || origin.base() != self.server {
            return Err(BAD_CONFIRMATION);
        }
        Ok(Confirmed(origin))
    }
}

pub(crate) struct Confirmed(Origin);
impl Confirmed {
    #[cfg(windows)]
    pub(crate) fn matches(&self, origin: &Origin) -> bool {
        self.0 == *origin
    }

    #[cfg(windows)]
    fn setup(&self, plan: &Plan) -> Result<Setup> {
        Setup::confirmed(
            self.0.clone(),
            plan.pages.clone(),
            plan.rules.clone(),
            plan.posts.clone(),
            plan.save_form.clone(),
            self,
        )
    }
}

#[cfg(test)]
fn fixture_plan(port: u16) -> Value {
    use serde_json::json;
    json!({
        "origin": format!("https://pinned.test:{port}"),
        "pinned_address": "192.168.0.1",
        "user": "reader",
        "order_id": "7",
        "order_text": "EXAMPLE-007",
        "pages": ["/index.php?mainmenu=home", "/list.php", "/card.php?id=7&save_lastsearch_values=1", "/memo/note.php?id=7", "/memo/editor.php"],
        "posts": {"sign_in":"/index.php?mainmenu=home","save":"/memo/note.php"},
        "order_field": "id",
        "save_fields": {"action":"save"},
        "save_submit": "modify",
        "read_rules": [
            {"path":"/list.php","query":{}},
            {"path":"/card.php","query":{"id":"7","save_lastsearch_values":"1"}},
            {"path":"/memo/note.php","query":{"id":"7"}},
            {"path":"/memo/note.php","query":{"action":"editnote_private","id":"7","token":null}}
        ],
        "selectors": {
            "user":"[name=u]", "secret_input":"[name=p]", "sign_in":"#login input[type=submit]",
            "signed_in":"#signed-in", "refused":"#refused", "list":"#records",
            "open_order":"#open-order", "open_note":"#open-note",
            "order":"#order", "note":"#note", "edit":"#edit", "editor":"textarea", "save":"[name=modify]"
        },
        "signed_in_text":"Signed in", "refused_text":"Refused"
    })
}

#[test]
fn strict_plan_and_typed_confirmation() {
    let good = fixture_plan(8443);
    let parse = |v: &Value| Plan::parse(v.to_string().as_bytes());
    let plan = parse(&good).unwrap();
    let _ = plan.confirm("pinned.test").unwrap().0;
    for wrong in ["Pinned.test", "pinned.test ", "https://pinned.test:8443"] {
        assert!(plan.confirm(wrong).is_err());
    }
    for key in ["extra", "password", "PasswordToken"] {
        let mut value = good.clone();
        value[key] = Value::String("unused".into());
        assert!(parse(&value).is_err());
    }
    let mut value = good.clone();
    value.as_object_mut().unwrap().remove("order_text");
    assert!(parse(&value).is_err());
    for card in [
        "/card.php?id=8&save_lastsearch_values=1",
        "/card.php?id=7",
        "/card.php?id=7&save_lastsearch_values=0",
    ] {
        let mut value = good.clone();
        value["pages"][2] = Value::String(card.into());
        assert!(parse(&value).is_err());
    }
    let mut value = good.clone();
    value["selectors"]["password"] = Value::String("unused".into());
    assert!(parse(&value).is_err());
    for address in ["8.8.8.8", "127.0.0.1", "100.128.0.1", "172.32.0.1"] {
        let mut value = good.clone();
        value["pinned_address"] = Value::String(address.into());
        assert!(parse(&value).is_err());
    }
    assert!(Plan::parse(&vec![b' '; PLAN_LIMIT as usize + 1][..]).is_err());
}

#[test]
fn rejects_duplicate_keys_at_every_depth() {
    for bad in [
        &br#"{"order_id":"7","order_id":"8"}"#[..],
        br#"{"read_rules":[{"query":{"id":"7","\u0069d":"8"}}]}"#,
        br#"{"save_fields":{"id":"7","id":"7"}}"#,
        br##"{"selectors":{"save":"#a","save":"#b"}}"##,
        br#"{"posts":{"save":"/one","save":"/two"}}"#,
        br#"{"mark":"one","mark":"two"}"#,
        br#"{"a":1,}"#,
        br#"[{} ,]"#,
        br#"[true false]"#,
        br#"{}[]"#,
    ] {
        assert!(unique_json(bad).is_none());
    }
    let good = fixture_plan(8443);
    assert_eq!(unique_json(good.to_string().as_bytes()), Some(good));
}

#[test]
fn order_binding_and_password_like_names() {
    use serde_json::json;
    let parse = |value: &Value| Plan::parse(value.to_string().as_bytes());
    let mut plan = fixture_plan(8443);
    plan["save_fields"] = json!({"id":"8","category":"7"});
    assert!(parse(&plan).is_err());
    plan["save_fields"] = json!({"category":"7"});
    let parsed = parse(&plan).unwrap();
    assert_eq!(parsed.save_form.0.get("id").map(String::as_str), Some("7"));
    plan["save_fields"] = json!({});
    assert!(parse(&plan).is_ok());

    for (key, value) in [
        ("order_field", json!("recordPassword")),
        ("save_fields", json!({"myPASSWORD":"7"})),
        ("save_submit", json!("PASSWORD-reset")),
        (
            "read_rules",
            json!([{"path":"/note","query":{"PasswordToken":null}}]),
        ),
    ] {
        let mut invalid = plan.clone();
        invalid[key] = value;
        assert!(parse(&invalid).is_err(), "{key}");
    }
}

#[test]
fn order_routes_and_rules_reject_conflicting_ids() {
    use serde_json::json;

    let good = fixture_plan(8443);
    for (route, index) in [
        ("/memo/note.php", 3),
        ("/memo/note.php?id=8", 3),
        ("/memo/editor.php?id=8", 4),
    ] {
        let mut plan = good.clone();
        plan["pages"][index] = json!(route);
        assert!(Plan::parse(plan.to_string().as_bytes()).is_err());
    }
    let mut plan = good.clone();
    plan["posts"]["save"] = json!("/memo/note.php?id=8");
    assert!(Plan::parse(plan.to_string().as_bytes()).is_err());

    for (key, value) in [
        ("id", Value::Null),
        ("id", json!("8")),
        ("record", json!("8")),
    ] {
        let mut plan = good.clone();
        plan["order_field"] = json!("record");
        let mut rule = json!({"path":"/memo/editor.php","query":{}});
        rule["query"][key] = value;
        plan["read_rules"].as_array_mut().unwrap().push(rule);
        assert!(Plan::parse(plan.to_string().as_bytes()).is_err());
    }
    let mut plan = good;
    plan["order_field"] = json!("record");
    plan["posts"]["save"] = json!("/memo/note.php?record=8");
    assert!(Plan::parse(plan.to_string().as_bytes()).is_err());
}
