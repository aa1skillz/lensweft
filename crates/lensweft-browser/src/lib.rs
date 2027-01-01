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
#[cfg(test)]
mod fixture_tls;
#[cfg(test)]
#[path = "../../../test-lab/support/loopback_tls.rs"]
mod loopback_tls;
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

#[cfg(any(test, windows))]
#[derive(Default)]
struct CellText {
    raw: String,
    visible: String,
    has_control: bool,
    has_text_input: bool,
    has_other_content: bool,
}

#[cfg(any(test, windows))]
impl CellText {
    fn collect(&mut self, node: &Value, visible: bool) -> Result<()> {
        let tag = node["nodeName"].as_str().ok_or(Error::Protocol)?;
        if tag == "TABLE" {
            return Err(Error::Shape);
        }
        if visible {
            match tag {
                "INPUT" => {
                    let kind = session::actions::attr(node, "type").unwrap_or("text");
                    if kind.eq_ignore_ascii_case("checkbox") || kind.eq_ignore_ascii_case("radio") {
                        self.has_other_content = true;
                    } else {
                        self.has_control = true;
                        self.has_text_input |= kind.eq_ignore_ascii_case("text")
                            || kind.eq_ignore_ascii_case("search");
                    }
                }
                "SELECT" | "TEXTAREA" | "BUTTON" => self.has_control = true,
                "#text" | "#comment" | "DIV" | "SPAN" | "LABEL" | "SCRIPT" | "STYLE" => {}
                _ => self.has_other_content = true,
            }
        }
        if tag == "#text" {
            let value = node["nodeValue"].as_str().ok_or(Error::Protocol)?;
            self.raw.push_str(value);
            if self.raw.len() > 8192 {
                return Err(Error::Limit);
            }
            if visible {
                self.visible.push_str(value);
            }
        }
        let visible =
            visible && !matches!(tag, "SCRIPT" | "STYLE" | "SELECT" | "TEXTAREA" | "BUTTON");
        for child in children(node)? {
            self.collect(child, visible)?;
        }
        Ok(())
    }
}

// One TH row, an optional adjacent filter row, and rectangular TD rows.
#[cfg(any(test, windows))]
fn table(node: &Value) -> Result<Table> {
    fn structural_children(node: &Value) -> Result<impl Iterator<Item = &Value> + Clone> {
        Ok(children(node)?
            .iter()
            .filter(|n| n["nodeName"] != "#comment"))
    }

    if node["nodeName"] != "TABLE" {
        return Err(Error::Shape);
    }
    let mut lines = Vec::new();
    for section in structural_children(node)? {
        match section["nodeName"].as_str() {
            Some("TR") => lines.push(section),
            Some("THEAD" | "TBODY" | "TFOOT") => lines.extend(structural_children(section)?),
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
    let mut leading_filter_width = None;
    for (index, line) in lines.into_iter().enumerate() {
        if line["nodeName"] != "TR" {
            return Err(Error::Shape);
        }
        let cells = structural_children(line)?;
        let width = cells.clone().count();
        if width > 32 {
            return Err(Error::Limit);
        }
        let mut row = Vec::new();
        let mut header = width != 0;
        let mut data = true;
        let mut filter = false;
        let mut filter_only = index == 0 || (index == 1 && leading_filter_width.is_none());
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
            let mut content = CellText::default();
            for child in children(cell)? {
                content.collect(child, true)?;
            }
            let value = content.visible.trim();
            filter |= if result.columns.is_empty() {
                content.has_control
            } else {
                content.has_text_input
            };
            filter_only &= !content.has_other_content && value.is_empty();
            bytes += content.raw.trim().len();
            if bytes > 1 << 20 {
                return Err(Error::Limit);
            }
            header &= cell["nodeName"] == "TH";
            data &= cell["nodeName"] == "TD";
            row.push(value.to_owned());
        }
        if result.columns.is_empty() {
            if index == 0 && data && filter_only && filter {
                leading_filter_width = Some(row.len());
                continue;
            }
            if !header {
                return Err(Error::Header);
            }
            if leading_filter_width.is_some_and(|width| width != row.len()) {
                return Err(Error::Shape);
            }
            let mut names = std::collections::HashSet::new();
            for name in row.iter().filter(|name| !name.is_empty()) {
                if !names.insert(name.clone()) {
                    return Err(Error::Header);
                }
            }
            for (column, name) in row
                .iter_mut()
                .enumerate()
                .filter(|(_, name)| name.is_empty())
            {
                let base = format!("Column {}", column + 1);
                *name = base.clone();
                let mut suffix = 2;
                while !names.insert(name.clone()) {
                    *name = format!("{base} ({suffix})");
                    suffix += 1;
                }
            }
            result.columns = row;
        } else if !data || row.len() != result.columns.len() {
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
    let header = row("TH", "Mã");
    let cell = &header["children"][0];
    doc["children"][0] = json!({"nodeName":"TR","childNodeCount":2,"children":[cell,cell]});
    rejects(&doc, Error::Header);
    doc["children"][0] = row("TH", "Mã");
    doc["children"][0]["childNodeCount"] = json!(2);
    rejects(&doc, Error::Protocol);
}

#[test]
fn table_with_filter_controls_and_unnamed_columns() {
    use serde_json::json;
    fn node(tag: &str, children: Vec<Value>) -> Value {
        json!({"nodeName":tag,"attributes":[],"childNodeCount":children.len(),"children":children})
    }
    fn txt(value: &str) -> Value {
        json!({"nodeName":"#text","nodeValue":value})
    }

    let filter = node(
        "TR",
        vec![
            node("TD", vec![node("DIV", vec![node("INPUT", vec![])])]),
            node(
                "TD",
                vec![
                    node("SELECT", vec![node("OPTION", vec![txt("Any")])]),
                    node("SCRIPT", vec![txt("ignored")]),
                ],
            ),
            node(
                "TD",
                vec![node("SPAN", vec![node("BUTTON", vec![txt("Search")])])],
            ),
        ],
    );
    let header = node(
        "TR",
        vec![
            node("TH", vec![]),
            node("TH", vec![txt("Column 1")]),
            node("TH", vec![txt("Column 1 (2)")]),
        ],
    );
    let checkbox = json!({"nodeName":"INPUT","attributes":["type","CHECKBOX"]});
    let data = node(
        "TR",
        vec![
            node("TD", vec![checkbox.clone()]),
            node(
                "TD",
                vec![
                    txt("Order"),
                    node("STYLE", vec![txt("ignored")]),
                    node("TEXTAREA", vec![txt("ignored")]),
                ],
            ),
            node("TD", vec![txt("4")]),
        ],
    );
    let total = node(
        "TR",
        vec![
            node("TD", vec![]),
            node("TD", vec![txt("Total")]),
            node("TD", vec![txt("4")]),
        ],
    );
    for prefix in [
        [filter.clone(), header.clone()],
        [header.clone(), filter.clone()],
    ] {
        let mut rows = prefix.to_vec();
        rows.extend([data.clone(), total.clone(), filter.clone()]);
        let parsed = table(&node("TABLE", vec![node("TBODY", rows)])).unwrap();
        assert_eq!(parsed.columns, ["Column 1 (3)", "Column 1", "Column 1 (2)"]);
        assert_eq!(
            parsed.rows,
            [["", "Order", "4"], ["", "Total", "4"], ["", "", ""]]
        );
    }
    let non_text_controls = node(
        "TR",
        ["BUTTON", "SELECT", "TEXTAREA"]
            .map(|tag| node("TD", vec![node(tag, vec![])]))
            .into(),
    );
    let search = json!({"nodeName":"INPUT","attributes":["type","search"]});
    let search_filter = node(
        "TR",
        vec![
            node("TD", vec![search]),
            node("TD", vec![]),
            node("TD", vec![]),
        ],
    );
    for (rows, expected) in [
        (
            [non_text_controls.clone(), header.clone(), data.clone()].to_vec(),
            1,
        ),
        (
            [header.clone(), non_text_controls, data.clone()].to_vec(),
            2,
        ),
        ([header.clone(), search_filter, data.clone()].to_vec(), 1),
    ] {
        assert_eq!(
            table(&node("TABLE", vec![node("TBODY", rows)]))
                .unwrap()
                .rows
                .len(),
            expected
        );
    }
    assert_eq!(text(&filter["children"][2]).unwrap(), "Search");
    for adjacent in [
        node(
            "TR",
            vec![
                node("TD", vec![checkbox]),
                node("TD", vec![]),
                node("TD", vec![]),
            ],
        ),
        data,
    ] {
        assert_eq!(
            table(&node("TABLE", vec![header.clone(), adjacent]))
                .unwrap()
                .rows
                .len(),
            1
        );
    }
    let nested = node("TR", vec![node("TD", vec![node("TABLE", vec![])]); 3]);
    assert_eq!(
        table(&node("TABLE", vec![header.clone(), nested])).err(),
        Some(Error::Shape)
    );
    assert_eq!(
        table(&node(
            "TABLE",
            vec![filter.clone(), filter.clone(), header.clone()]
        ))
        .err(),
        Some(Error::Header)
    );
    assert_eq!(
        table(&node(
            "TABLE",
            vec![filter, node("TR", vec![node("TH", vec![])])]
        ))
        .err(),
        Some(Error::Shape)
    );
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

#[test]
fn table_comments_do_not_count_as_structural_children() {
    use serde_json::json;
    let comment = json!({"nodeName":"#comment","nodeValue":"separator"});
    let header = json!({"nodeName":"TH","attributes":[]});
    let cell = json!({"nodeName":"TD","attributes":[]});
    let mut doc = json!({"nodeName":"TABLE","childNodeCount":3,"children":[
        {"nodeName":"THEAD","childNodeCount":1,"children":[
            {"nodeName":"TR","childNodeCount":32,"children":vec![header;32]}
        ]},
        comment,
        {"nodeName":"TBODY","childNodeCount":2,"children":[
            comment,
            {"nodeName":"TR","childNodeCount":33,"children":vec![cell;33]}
        ]}
    ]});
    let last = &mut doc["children"][2]["children"][1]["children"][16];
    *last = comment;
    let parsed = table(&doc).unwrap();
    assert_eq!(parsed.columns.len(), 32);
    assert_eq!(parsed.rows[0].len(), 32);
    let row = &mut doc["children"][2]["children"][1];
    row["childNodeCount"] = json!(32);
    assert_eq!(table(&doc).err(), Some(Error::Protocol));
    let row = &mut doc["children"][2]["children"][1];
    row["children"][16] = json!({"nodeName":"DIV","attributes":[]});
    row["children"].as_array_mut().unwrap().pop();
    assert_eq!(table(&doc).err(), Some(Error::Shape));
}
