//! Synthetic, test-only adapter. No workflow or live server admission.
//! Edge/Chrome major >= 136. Authenticode and additional signer revocation
//! checks start offline. Unknown status after one bounded retry fails.
//! Browser TLS verification stays enabled without overrides.
//! A hung first CreateProcessW can retain a Job handle. Browser switches
//! are not an OS firewall. See README.md for evidence limits.
#![cfg(any(test, feature = "live-note"))]

#[cfg(any(test, windows))]
use serde_json::Value;
#[cfg(any(test, windows))]
use std::io::{BufRead, Read};

#[cfg(all(test, windows))]
mod fixture;
#[cfg(any(test, windows))]
mod origin;
#[cfg(any(test, windows))]
use origin::Origin;
#[cfg(feature = "live-note")]
#[cfg(any(windows, test))]
mod live_note;
#[cfg(any(test, windows))]
mod revocation;
#[cfg(any(test, windows))]
mod session;
#[cfg(windows)]
mod windows;
#[cfg(all(feature = "live-note", windows))]
pub use live_note::main as live_note_main;

#[cfg(any(test, windows))]
type Result<T> = std::result::Result<T, Error>;

#[cfg(any(test, windows))]
#[derive(Clone, Debug, PartialEq)]
enum Error {
    Request {
        kind: &'static str,
        class: OriginClass,
    },
    Revoked,
    RevocationUnknown,
    RevocationTimeout,
    Protocol,
    Limit,
    Missing,
    Inactive,
    WrongControl,
    Readback,
    Changed,
    AlreadyThere,
    Ambiguous(usize),
    Header,
    Merged,
    Shape,
    #[cfg(windows)]
    Launch,
    Cleanup,
    Timeout,
    Stopped,
    Navigation(&'static str),
    Target {
        check: &'static str,
        kind: &'static str,
        waiting_for_debugger: Option<bool>,
        url_class: &'static str,
        stage: &'static str,
    },
}

#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum OriginClass {
    Same,
    Other,
}

#[cfg(any(test, windows))]
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(any(test, windows))]
const MAX_FRAME: u64 = 4 << 20;

#[cfg(any(test, windows))]
fn frame(reader: &mut impl BufRead) -> Result<Value> {
    let mut wire = session::actions::Packet(Vec::new());
    let bytes = &mut wire.0;
    reader
        .take(MAX_FRAME + 1)
        .read_until(0, bytes)
        .map_err(|_| Error::Protocol)?;
    if bytes.len() as u64 > MAX_FRAME {
        return Err(Error::Limit);
    }
    if bytes.pop() != Some(0) {
        return Err(Error::Protocol);
    }
    serde_json::from_slice(bytes).map_err(|_| Error::Protocol)
}

// One pending top-level GET, consumed once. Even the other fixture page,
// redirects and subresources at the approved origin need separate admission.
#[cfg(any(test, windows))]
fn admit(p: &Value, main: &str, pending: &mut Option<String>) -> bool {
    let allowed = pending.as_ref().is_some_and(|url| {
        p["frameId"] == main
            && p["resourceType"] == "Document"
            && p["request"]["method"] == "GET"
            && p["request"]["url"] == *url
            && p.get("redirectedRequestId").is_none()
    });
    if allowed {
        pending.take();
    }
    allowed
}

#[cfg(any(test, windows))]
fn one(nodes: &Value) -> Result<&Value> {
    match nodes.as_array().ok_or(Error::Protocol)?.as_slice() {
        [] => Err(Error::Missing),
        [node] => Ok(node),
        many => Err(Error::Ambiguous(many.len())),
    }
}

#[cfg(any(test, windows))]
fn children(node: &Value) -> Result<&[Value]> {
    let list = match node.get("children") {
        Some(v) => v.as_array().ok_or(Error::Protocol)?.as_slice(),
        None => &[],
    };
    if node["childNodeCount"].as_u64().unwrap_or(0) != list.len() as u64 {
        return Err(Error::Protocol);
    }
    Ok(list)
}

#[cfg(any(test, windows))]
fn text(node: &Value) -> Result<String> {
    fn collect(node: &Value, out: &mut String) -> Result<()> {
        if node["nodeName"] == "#text" {
            out.push_str(node["nodeValue"].as_str().ok_or(Error::Protocol)?);
            if out.len() > 8192 {
                return Err(Error::Limit);
            }
        }
        for child in children(node)? {
            collect(child, out)?;
        }
        Ok(())
    }
    let mut out = String::new();
    collect(node, &mut out)?;
    Ok(out.trim().to_owned())
}

#[cfg(any(test, windows))]
struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

// A leading TH row, an optional input filter row, then rectangular TD rows.
#[cfg(any(test, windows))]
fn table(node: &Value) -> Result<Table> {
    if node["nodeName"] != "TABLE" {
        return Err(Error::Shape);
    }
    let mut lines = Vec::new();
    for section in children(node)? {
        match section["nodeName"].as_str() {
            Some("TR") => lines.push(section),
            Some("THEAD" | "TBODY" | "TFOOT") => lines.extend(children(section)?),
            _ => return Err(Error::Shape),
        }
    }
    if lines.len() > 501 {
        return Err(Error::Limit);
    }
    let mut result = Table {
        columns: vec![],
        rows: vec![],
    };
    let mut bytes = 0;
    for (index, line) in lines.into_iter().enumerate() {
        if line["nodeName"] != "TR" {
            return Err(Error::Shape);
        }
        let cells = children(line)?;
        if cells.len() > 32 {
            return Err(Error::Limit);
        }
        let mut row = Vec::new();
        let mut filter = false;
        let mut filter_only = index == 1;
        for cell in cells {
            let attrs = cell["attributes"].as_array().ok_or(Error::Protocol)?;
            if !attrs.len().is_multiple_of(2) {
                return Err(Error::Protocol);
            }
            for pair in attrs.as_chunks::<2>().0 {
                if matches!(pair[0].as_str(), Some("rowspan" | "colspan")) && pair[1] != "1" {
                    return Err(Error::Merged);
                }
            }
            let value = text(cell)?;
            if filter_only {
                match children(cell)? {
                    [] => {}
                    [input]
                        if input["nodeName"] == "INPUT"
                            && matches!(
                                session::actions::attr(input, "type"),
                                None | Some("text" | "search")
                            ) =>
                    {
                        filter = true;
                    }
                    _ => filter_only = false,
                }
            }
            bytes += value.len();
            if bytes > 1 << 20 {
                return Err(Error::Limit);
            }
            if index == 0 {
                if cell["nodeName"] != "TH" || value.is_empty() || row.contains(&value) {
                    return Err(Error::Header);
                }
            } else if cell["nodeName"] != "TD" {
                return Err(Error::Shape);
            }
            row.push(value);
        }
        if index == 0 {
            result.columns = row;
        } else if row.len() != result.columns.len() {
            return Err(Error::Shape);
        } else if !(filter_only && filter) {
            result.rows.push(row);
        }
    }
    if result.columns.is_empty() {
        return Err(Error::Header);
    }
    Ok(result)
}

#[test]
fn bounded_nul_frames() {
    let mut input = &b"{}\0[]\0{}"[..];
    assert!(frame(&mut input).unwrap().is_object());
    assert!(frame(&mut input).unwrap().is_array());
    assert_eq!(frame(&mut input), Err(Error::Protocol));
    assert_eq!(
        frame(&mut vec![1; MAX_FRAME as usize + 1].as_slice()),
        Err(Error::Limit)
    );
}

#[test]
fn exact_document_once() {
    use serde_json::json;
    let url = "http://127.0.0.1:1234/orders";
    let mut pending = Some(url.to_owned());
    let request =
        json!({"frameId":"f","resourceType":"Document","request":{"url":url,"method":"GET"}});
    for (path, value) in [
        ("/frameId", "other"),
        ("/resourceType", "Image"),
        ("/request/method", "POST"),
        ("/request/url", "http://127.0.0.1:1234/orders?x"),
        ("/request/url", "http://127.0.0.1:1235/orders"),
    ] {
        let mut changed = request.clone();
        *changed.pointer_mut(path).unwrap() = json!(value);
        assert!(!admit(&changed, "f", &mut pending));
    }
    let mut redirect = request.clone();
    redirect["redirectedRequestId"] = json!("id");
    assert!(!admit(&redirect, "f", &mut pending));
    assert!(admit(&request, "f", &mut pending));
    assert!(!admit(&request, "f", &mut pending));
}

#[test]
fn exact_match_and_complete_table() {
    use serde_json::json;
    assert_eq!(one(&json!([])), Err(Error::Missing));
    assert_eq!(one(&json!([1, 2, 3])), Err(Error::Ambiguous(3)));
    assert_eq!(one(&json!([1])).unwrap(), 1);
    let row = |tag: &str, s: &str| {
        json!({"nodeName":"TR","childNodeCount":1,"children":[
        {"nodeName":tag,"attributes":[],"childNodeCount":1,"children":[{"nodeName":"#text","nodeValue":s}]}]})
    };
    let mut doc = json!({"nodeName":"TABLE","childNodeCount":2,"children":[row("TH","Mã"),row("TD"," Đơn ")]});
    assert!(table(&doc).unwrap().rows[0][0] == "Đơn");
    let rejects = |d: &Value, e| assert_eq!(table(d).err(), Some(e));
    doc["children"][1]["children"][0]["attributes"] = json!(["rowspan", "0"]);
    rejects(&doc, Error::Merged);
    doc["children"][1] = row("TD", &"a".repeat(8193));
    rejects(&doc, Error::Limit);
    doc["children"][1] = json!({"nodeName":"TR"});
    rejects(&doc, Error::Shape);
    doc["children"][0] = row("TH", " ");
    rejects(&doc, Error::Header);
    let header = row("TH", "Mã");
    let cell = &header["children"][0];
    doc["children"][0] = json!({"nodeName":"TR","childNodeCount":2,"children":[cell,cell]});
    rejects(&doc, Error::Header);
    doc["children"][0] = row("TH", "Mã");
    doc["children"][0]["childNodeCount"] = json!(2);
    rejects(&doc, Error::Protocol);
}

#[test]
fn excessive_rows_or_columns_are_refused_before_extraction() {
    use serde_json::json;
    let mut doc = json!({"nodeName":"TABLE","childNodeCount":502,"children":vec![json!({"nodeName":"TR"});502]});
    assert_eq!(table(&doc).err(), Some(Error::Limit));
    doc["childNodeCount"] = json!(1);
    doc["children"] =
        json!([{"nodeName":"TR","childNodeCount":33,"children":vec![Value::Null;33]}]);
    assert_eq!(table(&doc).err(), Some(Error::Limit));
}
