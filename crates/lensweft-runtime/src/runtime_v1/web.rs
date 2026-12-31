//! `http.request` version 2: read the text at one https address (GET).
//!
//! The runtime opens no connection. Every request goes through the host, which
//! must have the consent for this step of this run before its first step.
//!
//! The name of the server and the connection are written in the step itself.
//! Only the path can come from data, so data never chooses where it is sent.
mod confirmed;
mod projection;
pub use confirmed::{ConfirmedWeb, WebGet};

use super::{operation::Binding, Budget, Failure, Phase, RunKey, StepNotes, Value, MAX_NODES};
use lensweft_connections::{ConnectionId, Host as Server};
use lensweft_editor::{
    web_table::{Pages, Projection},
    CatalogAction, Id, Input, Node, Scalar, WorkflowDocument,
};
use lensweft_web::{Address, Answer, Limits, WebError, MAX_ADDRESS_BYTES};
use std::{collections::HashMap, fmt::Write, time::Duration};

/// The largest answer that a step takes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024 * 1024;
/// The time for one request when the step names none, in seconds.
pub const DEFAULT_WEB_SECONDS: u32 = 30;
pub const MAX_WEB_SECONDS: u32 = 300;

/// One step that would ask a server, for the host to show and confirm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WebNeed {
    /// The calls around the step, from the outside.
    pub calls: Vec<Id>,
    pub node: Id,
    pub server: Server,
    pub connection: Option<ConnectionId>,
    /// The path as it is typed. None when the run makes it from its data: say
    /// then that data of the workflow is sent to the server.
    pub path: Option<String>,
    pub pages: Option<Pages>,
}

impl WebNeed {
    pub fn max_requests(&self) -> usize {
        self.pages.as_ref().map_or(1, |pages| pages.max_pages)
    }
}

/// What one step asks for before the run.
#[derive(Clone, Copy)]
pub struct WebClaim<'a> {
    /// Bound grant checks by the same absolute deadline as the run.
    pub deadline: lensweft_wait::Deadline,
    pub stopped: &'a dyn Fn() -> bool,
    pub calls: &'a [Id],
    pub node: &'a Id,
    pub server: &'a Server,
    pub connection: Option<&'a ConnectionId>,
    /// None when it is only known while the run makes it.
    pub path: Option<&'a str>,
    pub pages: Option<&'a Pages>,
}

/// One request of one step.
#[derive(Clone, Copy)]
pub struct WebRead<'a> {
    pub calls: &'a [Id],
    pub node: &'a Id,
    pub address: &'a Address,
    pub page_index: Option<usize>,
    pub connection: Option<&'a ConnectionId>,
}

/// Why nothing was sent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WebRefusal {
    /// Nobody confirmed this step for this run.
    NotConfirmed,
    /// This computer has no connection with this ID, or no secret for it.
    NoConnection,
    /// The credential reviewed for this run was replaced, removed or has no version.
    ConnectionChanged,
    /// Too many requests are still ending.
    TooManyRequestsEnding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WebProblem {
    Refused(WebRefusal),
    /// The path that the run made cannot be a part of an address.
    Address,
    Failed(WebError),
    /// The server answered with this status, which is not one of success.
    Status(u16),
    /// The answer is no text, or not in the letters that the server named.
    NotText,
    /// JSON was invalid or the selected value was not an array.
    JsonList,
    /// A page contained more rows than its declared short-page size.
    PageSize,
    /// The last allowed request did not establish the end of the list.
    PageLimit,
    RowLimit,
}

impl WebProblem {
    /// Whether a Try can go on after it. What nobody allowed is never passed over.
    pub(super) fn can_be_caught(self) -> bool {
        !matches!(
            self,
            Self::Refused(_)
                | Self::Failed(
                    WebError::Refused(_) | WebError::Stopped | WebError::TooManyRequestsEnding
                )
        )
    }
}

impl From<WebError> for WebProblem {
    fn from(error: WebError) -> Self {
        Self::Failed(error)
    }
}

/// The host's side of every request. Nothing else in a run uses the network.
pub trait WebHost {
    /// Asked for every such step of the plan, in untaken branches too, before any
    /// step runs. An error refuses the run.
    fn grants(&self, run: &RunKey, claim: WebClaim<'_>) -> Result<(), WebRefusal>;

    /// The answer, whatever its status is. It follows no redirect, and takes the
    /// secret out of the answer. It looks at `stopped` often and then returns at
    /// once.
    fn get(
        &self,
        read: WebRead<'_>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Answer, WebProblem>;
}

pub(super) struct WebStep<'a> {
    server: Server,
    connection: Option<ConnectionId>,
    path: Binding<'a>,
    time: Duration,
    destination: &'a Id,
    projection: Option<Box<Projection>>,
}

impl<'a> WebStep<'a> {
    pub(super) fn admit(node: &'a CatalogAction, version: u32) -> Result<Self, Failure> {
        let bindings = node.bindings();
        let input = |key: &str| bindings.inputs.get(key);
        let server = match input("host") {
            Some(Input::Text(host)) => Server::read(host),
            _ => return Err(Failure::InvalidBinding),
        };
        let server = server.ok_or(Failure::UnsupportedOption("host"))?;
        let connection = match input("connection") {
            None => None,
            Some(Input::Text(id)) => {
                Some(ConnectionId::new(id).ok_or(Failure::UnsupportedOption("connection"))?)
            }
            Some(_) => return Err(Failure::InvalidBinding),
        };
        let seconds = match input("timeout") {
            None => DEFAULT_WEB_SECONDS,
            Some(Input::Integer(seconds)) => u32::try_from(*seconds)
                .ok()
                .filter(|seconds| (1..=MAX_WEB_SECONDS).contains(seconds))
                .ok_or(Failure::UnsupportedOption("timeout"))?,
            Some(_) => return Err(Failure::InvalidBinding),
        };
        let path = Binding::text(input("path").ok_or(Failure::InvalidBinding)?)?;
        let projection = if version == lensweft_catalog::HTTP_TABLE_VERSION {
            let projection = Projection::from_input(input("projection"))
                .ok_or(Failure::UnsupportedOption("projection"))?;
            Some(Box::new(projection))
        } else {
            None
        };
        if let Binding::Literal(path) = path {
            address(&server, path).ok_or(Failure::UnsupportedOption("path"))?;
            if let Some(pages) = projection.as_ref().and_then(|p| p.pages.as_ref()) {
                page_address(&server, path, pages, pages.max_pages - 1)
                    .ok_or(Failure::UnsupportedOption("path"))?;
            }
        }
        let output = if projection.is_some() {
            "table"
        } else {
            "text"
        };
        Ok(Self {
            server,
            connection,
            path,
            time: Duration::from_secs(seconds.into()),
            destination: bindings
                .outputs
                .get(output)
                .ok_or(Failure::InvalidBinding)?,
            projection,
        })
    }

    pub(super) fn path(&self) -> &Binding<'a> {
        &self.path
    }

    pub(super) fn output(&self) -> (&'a Id, Scalar) {
        (
            self.destination,
            if self.projection.is_some() {
                Scalar::DataTable
            } else {
                Scalar::Text
            },
        )
    }

    fn pages(&self) -> Option<&Pages> {
        self.projection.as_ref()?.pages.as_ref()
    }

    fn typed_path(&self) -> Option<&'a str> {
        match self.path {
            Binding::Literal(path) => Some(path),
            Binding::Reference(_) => None,
        }
    }

    pub(super) fn claim<'v>(
        &'v self,
        calls: &'v [Id],
        node: &'v Id,
        deadline: lensweft_wait::Deadline,
        stopped: &'v dyn Fn() -> bool,
    ) -> WebClaim<'v> {
        WebClaim {
            deadline,
            stopped,
            calls,
            node,
            server: &self.server,
            connection: self.connection.as_ref(),
            path: self.typed_path(),
            pages: self.pages(),
        }
    }

    /// The time for the answer is no working time of the run, but all of it
    /// counts for the longest time that a run may take.
    pub(super) fn evaluate(
        &self,
        node: &Id,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        budget: &mut Budget<'_>,
        notes: &mut StepNotes,
        mut progress: impl FnMut(Phase),
    ) -> Result<(Vec<Value>, usize), Failure> {
        let path = self.path.resolve(host, values)?;
        if let Some(projection) = &self.projection {
            let pages = projection.pages.as_ref();
            let mut table = projection::Table::new(projection);
            let max = pages.map_or(1, |p| p.max_pages);
            // Validate the widest page index before issuing even the first request.
            if let Some(pages) = pages {
                page_address(&self.server, path, pages, max - 1).ok_or(WebProblem::Address)?;
            }
            for index in 0..max {
                budget.check()?;
                let target = match pages {
                    Some(pages) => page_address(&self.server, path, pages, index),
                    None => address(&self.server, path),
                }
                .ok_or(WebProblem::Address)?;
                if pages.is_some() {
                    progress(Phase::WebPage {
                        number: index + 1,
                        max,
                        rows: table.len(),
                    });
                }
                let answer = self.get(
                    node,
                    &target,
                    pages.map(|_| index),
                    lensweft_editor::workflow::JsonValue::MAX_WEB_PAGE_BYTES,
                    budget,
                )?;
                if pages.and_then(|p| p.stop_status) == Some(answer.status) {
                    return Ok(table.finish(notes));
                }
                let text = response_text(&answer)?;
                let count = table.add(&text, || budget.check())?;
                let short = pages.and_then(|p| p.short_page);
                if short.is_some_and(|size| count > size) {
                    return Err(WebProblem::PageSize.into());
                }
                if pages.is_none() || count == 0 || short.is_some_and(|size| count < size) {
                    budget.check()?;
                    return Ok(table.finish(notes));
                }
                if let Some(pages) = pages.filter(|p| p.pause_ms > 0 && index + 1 < max) {
                    let pause = Duration::from_millis(pages.pause_ms);
                    budget.waiting(pause, |budget| {
                        budget
                            .control
                            .delay(pause, budget.deadline)
                            .map_err(Failure::Wait)
                    })?;
                }
            }
            return Err(WebProblem::PageLimit.into());
        }
        let address = address(&self.server, path).ok_or(WebProblem::Address)?;
        let answer = self.get(node, &address, None, MAX_ANSWER_BYTES, budget)?;
        let text = response_text(&answer)?;
        budget.check()?;
        let size = answer.bytes.len() + text.len();
        Ok((vec![Value::Text(text)], size))
    }

    fn get(
        &self,
        node: &Id,
        address: &Address,
        page_index: Option<usize>,
        bytes: usize,
        budget: &mut Budget<'_>,
    ) -> Result<Answer, Failure> {
        let web = budget
            .web
            .ok_or(WebProblem::Refused(WebRefusal::NotConfirmed))?;
        budget.check()?;
        budget.waiting(self.time, |budget| {
            let read = WebRead {
                calls: &budget.calls,
                node,
                address,
                page_index,
                connection: self.connection.as_ref(),
            };
            let limits = Limits {
                bytes,
                time: self.time.min(budget.deadline.remaining()),
            };
            let answer = web.get(read, limits, &|| budget.poll().is_err());
            // Stop and the end of the run come before whatever the host says.
            budget.check()?;
            let answer = answer?;
            if answer.bytes.len() > bytes {
                return Err(WebProblem::Failed(WebError::TooLarge).into());
            }
            Ok(answer)
        })
    }
}

fn page_address(server: &Server, path: &str, pages: &Pages, index: usize) -> Option<Address> {
    address(server, &pages.path(path, index)?)
}

fn response_text(answer: &Answer) -> Result<String, WebProblem> {
    if !(200..300).contains(&answer.status) {
        return Err(WebProblem::Status(answer.status));
    }
    decode(answer).ok_or(WebProblem::NotText)
}

impl From<WebProblem> for Failure {
    fn from(problem: WebProblem) -> Self {
        Self::Web(problem)
    }
}

/// The path on this server, and on no other. Letters that an address does not
/// have are written as `%C3%A9`, as a browser does. A `#` is one of them: in data
/// it is a sign like any other. `%`, `?` and `&` stay what they are.
pub fn address(server: &Server, path: &str) -> Option<Address> {
    // Data can be a long text, and writing it only to refuse it would take long.
    let fits = path.starts_with('/') && path.len() <= MAX_ADDRESS_BYTES;
    if !fits || path.chars().any(char::is_control) {
        return None;
    }
    let mut text = format!("https://{server}");
    for byte in path.bytes() {
        if byte.is_ascii_graphic() && !b"\"#<>\\^`{|}".contains(&byte) {
            text.push(byte.into());
        } else {
            write!(text, "%{byte:02X}").ok()?;
        }
    }
    Address::read(&text).filter(|address| address.host() == server)
}

/// By the first bytes, by the letters that the server names, or as UTF-8.
/// Nothing is replaced: a letter that does not fit makes it no text.
fn decode(answer: &Answer) -> Option<String> {
    let bytes = &answer.bytes[..];
    let mut declared = None;
    let mut utf16 = false;
    for part in answer
        .content_type
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .skip(1)
    {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        if !key.trim().eq_ignore_ascii_case("charset") {
            continue;
        }
        if declared.is_some() {
            return None;
        }
        let name = value.trim();
        let name = match name.strip_prefix('"') {
            Some(rest) => rest.strip_suffix('"')?,
            None => name,
        };
        if name.eq_ignore_ascii_case("us-ascii") && !bytes.is_ascii() {
            return None;
        }
        utf16 = name.eq_ignore_ascii_case("utf-16");
        declared = Some(encoding_rs::Encoding::for_label_no_replacement(
            name.as_bytes(),
        )?);
    }
    let (encoding, bytes) = match encoding_rs::Encoding::for_bom(bytes) {
        Some((encoding, mark))
            if declared.is_none_or(|name| name == encoding)
                || (utf16
                    && (encoding == encoding_rs::UTF_16LE
                        || encoding == encoding_rs::UTF_16BE)) =>
        {
            (encoding, &bytes[mark..])
        }
        Some(_) => return None,
        None => (declared.unwrap_or(encoding_rs::UTF_8), bytes),
    };
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    (!text.contains('\0')).then(|| text.into_owned())
}

#[cfg(test)]
mod decode_tests {
    use super::*;

    #[test]
    fn a_generic_utf16_label_takes_its_endianness_from_the_bom() {
        let mut answer = Answer {
            status: 200,
            bytes: vec![0xfe, 0xff, 0, b'a'],
            content_type: Some(r#"text/plain; charset="UTF-16""#.into()),
            redirect: None,
        };
        assert_eq!(decode(&answer).as_deref(), Some("a"));
        answer.content_type = Some("text/plain; charset=utf-16le".into());
        assert_eq!(decode(&answer), None);
        answer.content_type = Some("text/plain; charset=utf-16".into());
        answer.bytes = vec![0xff, 0xfe, b'a', 0];
        assert_eq!(decode(&answer).as_deref(), Some("a"));
        answer.bytes = vec![0xef, 0xbb, 0xbf, b'a'];
        assert_eq!(decode(&answer), None);
    }
}

/// Every step that would ask a server, in document order, once for each call of a
/// subflow. A step that this version cannot run is left out: the run itself
/// refuses and names it.
pub fn web_needs(document: &WorkflowDocument) -> Vec<WebNeed> {
    let mut needs = Needs {
        subflows: document,
        calls: Vec::new(),
        called: 0,
        found: Vec::new(),
    };
    needs.nodes(document.body());
    needs.found
}

struct Needs<'a> {
    subflows: &'a WorkflowDocument,
    calls: Vec<Id>,
    /// Steps seen inside calls: calls in calls can be very many.
    called: usize,
    found: Vec<WebNeed>,
}

impl Needs<'_> {
    fn nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            self.called += usize::from(!self.calls.is_empty());
            // The run refuses a plan of so many steps.
            if self.called > MAX_NODES {
                return;
            }
            match node {
                Node::Action {
                    id,
                    action: action @ lensweft_editor::Action::Catalog(step),
                } if is_web(action.id(), action.version()) => {
                    let Ok(step) = WebStep::admit(step, action.version()) else {
                        continue;
                    };
                    let pages = step.pages().cloned();
                    self.found.push(WebNeed {
                        pages,
                        calls: self.calls.clone(),
                        node: id.clone(),
                        path: step.typed_path().map(str::to_owned),
                        server: step.server,
                        connection: step.connection,
                    });
                }
                Node::Call { id, subflow, .. } => {
                    let Some(subflow) = self.subflows.subflow(subflow) else {
                        continue;
                    };
                    self.calls.push(id.clone());
                    self.nodes(subflow.document.body());
                    self.calls.pop();
                }
                node => {
                    for (_, body) in node.arms() {
                        self.nodes(body);
                    }
                }
            }
        }
    }
}

fn is_web(id: &str, version: u32) -> bool {
    id == lensweft_catalog::HTTP_REQUEST_ID && lensweft_catalog::is_http_get_version(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_can_change_the_path_and_never_the_server() {
        let server = Server::read("api.example.com:8443").unwrap();
        for (path, target) in [
            ("/", "/"),
            ("/v1/orders?id=7&all=1", "/v1/orders?id=7&all=1"),
            ("/tìm?q=a b", "/t%C3%ACm?q=a%20b"),
            ("/find?q=#12", "/find?q=%2312"),
            ("/a%20b", "/a%20b"),
            ("//evil.example/x", "//evil.example/x"),
            ("/\\evil.example", "/%5Cevil.example"),
            ("/@evil.example", "/@evil.example"),
        ] {
            let address = address(&server, path).unwrap_or_else(|| panic!("{path}"));
            assert_eq!(address.target(), target);
            assert_eq!(address.host(), &server);
        }
        for path in [
            "",
            "v1",
            ".evil.example/",
            "@evil.example/",
            "?a=1",
            "/a\r\nHost: evil.example",
            "/v1/../admin",
            &format!("/{}", "a".repeat(8192)),
        ] {
            assert!(address(&server, path).is_none(), "{path}");
        }
    }

    #[test]
    fn an_answer_is_read_in_the_letters_it_is_written_in() {
        let read = |kind: Option<&str>, bytes: &[u8]| {
            decode(&Answer {
                status: 200,
                content_type: kind.map(str::to_owned),
                redirect: None,
                bytes: bytes.to_vec(),
            })
        };
        let json = Some("application/json");
        assert_eq!(read(json, "Đơn".as_bytes()).as_deref(), Some("Đơn"));
        assert_eq!(read(None, b"").as_deref(), Some(""));
        assert_eq!(read(json, b"\xEF\xBB\xBF[]").as_deref(), Some("[]"));
        let latin = Some("text/csv; header=present; Charset=\"iso-8859-1\"");
        assert_eq!(read(latin, b"caf\xE9").as_deref(), Some("café"));
        assert_eq!(read(json, b"\xFF\xFEa\0").as_deref(), Some("a"));
        for (kind, bytes) in [
            (json, &b"caf\xE9"[..]),
            (Some("text/plain; charset=klingon"), b"a"),
            (Some("text/plain; charset=utf-8"), b"\xff\xfea\0"),
            (Some("text/plain; charset=us-ascii"), b"\xe9"),
            (Some("text/plain; charset=utf-8; charset=utf-16"), b"a"),
            (Some("text/plain; charset"), b"a"),
            (Some("application/pdf"), b"%PDF\0"),
        ] {
            assert_eq!(read(kind, bytes), None);
        }
    }
}
