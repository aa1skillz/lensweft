//! The requests disclosed to the user and the host created from that same list.
use super::*;
use lensweft_connections::{Connection, SavedConnection};
use lensweft_runtime::runtime_v1::{self, ConfirmedWeb, RunKey, WebNeed, WebProblem, WebRefusal};
use lensweft_web::WebError;

pub(super) const WINDOWS_ONLY: Msg = Msg::Source(
    "HTTP requests run only in Windows Studio.",
    "Yêu cầu HTTP chỉ chạy trong Studio trên Windows.",
);

pub(super) const CHANGED: Msg = Msg::Source(
    "The workflow changed. Start again to review a new run.",
    "Quy trình đã thay đổi. Hãy chạy lại để xem lượt chạy mới.",
);

pub(super) const STOP_NOTICE: Msg = Msg::Source(
    "Stop ends the wait. A request that has begun may still reach the server.",
    "Dừng sẽ kết thúc chờ. Yêu cầu đã bắt đầu vẫn có thể đến máy chủ.",
);

pub(super) const UNCERTAIN: Msg = Msg::Source(
    "The run ended without a report. A request that began may still have reached its server.",
    "Lượt chạy kết thúc mà không có báo cáo. Yêu cầu đã bắt đầu có thể đã đến máy chủ.",
);

pub(super) const REQUEST: Msg = Msg::Source("Send HTTP request", "Gửi yêu cầu HTTP");

pub(super) struct WebRun {
    key: RunKey,
    needs: Vec<WebNeed>,
    pub(super) connections: Vec<Connection>,
    #[cfg(test)]
    fake: Option<FakeWeb>,
}

#[cfg(test)]
#[derive(Clone)]
pub(super) struct FakeWeb {
    pub(super) store: web_connections::Store,
    pub(super) send: lensweft_runtime::runtime_v1::WebGet,
}

impl Studio {
    pub(super) fn web_available(&self) -> bool {
        #[cfg(test)]
        if self.fake_web.is_some() {
            return true;
        }
        cfg!(windows)
    }
}

impl WebRun {
    pub(super) fn prepare(
        studio: &Studio,
        key: RunKey,
        needs: Vec<WebNeed>,
        once: &[Id],
        catalog: &[SavedConnection],
    ) -> Result<(Self, String), WebProblem> {
        let mut connections = Vec::new();
        let draft = studio.document.editable().expect("run has a document");
        let locale = studio.locale;
        let detail = details(draft, locale, &needs, once, |need| {
            let Some(id) = &need.connection else {
                return Ok(locale.label(Msg::Source("No connection", "Không dùng kết nối")));
            };
            let saved = catalog
                .iter()
                .find(|saved| {
                    saved.connection().id() == id && saved.connection().host() == &need.server
                })
                .ok_or(WebRefusal::NoConnection)?;
            if !saved.connection().versioned() {
                return Err(WebRefusal::ConnectionChanged);
            }
            if !connections.contains(saved.connection()) {
                connections.push(saved.connection().clone());
            }
            Ok(saved.name())
        })?;
        Ok((
            Self {
                key,
                needs,
                connections,
                #[cfg(test)]
                fake: studio.fake_web.clone(),
            },
            detail,
        ))
    }

    pub(super) fn matches(&self, key: &RunKey, needs: &[WebNeed]) -> bool {
        self.key == *key && self.needs == needs
    }

    pub(super) fn host<'a>(&'a self, stopped: &'a dyn Fn() -> bool) -> Option<ConfirmedWeb<'a>> {
        #[cfg(test)]
        if let Some(fake) = &self.fake {
            return Some(ConfirmedWeb {
                run: &self.key,
                confirmed: &self.needs,
                connections: &self.connections,
                store: fake.store.clone(),
                preflight_stopped: stopped,
                send: fake.send,
            });
        }
        #[cfg(windows)]
        {
            Some(ConfirmedWeb::windows(
                &self.key,
                &self.needs,
                &self.connections,
                stopped,
            ))
        }
        #[cfg(not(windows))]
        {
            let _ = (&self.connections, stopped);
            None
        }
    }
}

#[derive(Clone, Copy)]
struct Repeat {
    each: bool,
    retry: bool,
    max: usize,
}

fn step_in<'a>(
    body: &'a [Node],
    id: &Id,
    number: &mut usize,
    repeat: Repeat,
    once: &[Id],
) -> Option<(&'a Node, Repeat)> {
    for node in body {
        *number += 1;
        if node.id() == id {
            return Some((node, repeat));
        }
        let once_here = once.contains(node.id());
        if let Some(found) = node.arms().find_map(|(branch, arm)| {
            let attempts = match node {
                Node::ForEach { .. } if !once_here => runtime_v1::MAX_LOOP_ITEMS,
                Node::Try { retry, .. } if !once_here && branch == Branch::Try => {
                    usize::from(retry.attempts())
                }
                _ => 1,
            };
            let repeat = Repeat {
                each: repeat.each || (matches!(node, Node::ForEach { .. }) && attempts > 1),
                retry: repeat.retry || (matches!(node, Node::Try { .. }) && attempts > 1),
                max: repeat
                    .max
                    .saturating_mul(attempts)
                    .min(runtime_v1::MAX_EXECUTED_STEPS),
            };
            step_in(arm, id, number, repeat, once)
        }) {
            return Some(found);
        }
    }
    None
}

fn single_line_name(name: &str) -> String {
    run_results::readable(name).replace('\n', "[U+000A]")
}

fn step(draft: &Draft, need: &WebNeed, locale: Locale, mut once: &[Id]) -> (String, Repeat) {
    let mut body = draft.document().body();
    let mut places = Vec::new();
    let mut repeat = Repeat {
        each: false,
        retry: false,
        max: 1,
    };
    for id in need.calls.iter().chain([&need.node]) {
        let mut number = 0;
        let Some((node, found_repeat)) = step_in(body, id, &mut number, repeat, once) else {
            places.push(id.as_str().to_owned());
            break;
        };
        repeat = found_repeat;
        if let Node::Call { subflow, .. } = node
            && let Some(subflow) = draft.document().subflow(subflow)
        {
            places.push(format!("{number}. {}", single_line_name(&subflow.name)));
            body = subflow.document.body();
            once = &[];
        } else {
            let title = if need.calls.is_empty() {
                draft.localized_title(node, locale)
            } else {
                locale.label(REQUEST)
            };
            places.push(format!("{number}. {}", single_line_name(title)));
        }
    }
    (places.join(" / "), repeat)
}

fn details<'a>(
    draft: &Draft,
    locale: Locale,
    needs: &[WebNeed],
    once: &[Id],
    mut connection_name: impl FnMut(&WebNeed) -> Result<&'a str, WebRefusal>,
) -> Result<String, WebProblem> {
    use std::fmt::Write as _;
    let mut detail = locale
        .label(Msg::Source(
            "Allow these GET requests for this run only.",
            "Cho phép các yêu cầu GET dưới đây chỉ trong lượt chạy này.",
        ))
        .to_owned();
    let connection = locale.label(Msg::Source("Connection", "Kết nối"));
    for need in needs {
        let (step, repeat) = step(draft, need, locale, once);
        let server = &need.server;
        let name = single_line_name(connection_name(need).map_err(WebProblem::Refused)?);
        let target = match &need.path {
            Some(path) => lensweft_runtime::runtime_v1::web_address(server, path)
                .ok_or(WebProblem::Address)?
                .target(),
            None => locale
                .label(Msg::Source(
                    "Path made from this workflow’s data",
                    "Đường dẫn tạo từ dữ liệu của quy trình này",
                ))
                .to_owned(),
        };
        let _ = write!(detail, "\n\n{step}\nGET https://{server}");
        if need.path.is_some() {
            detail.push_str(&target);
        } else {
            let _ = write!(detail, "\n{target}");
        }
        let _ = write!(detail, "\n{connection} · {name}");
        if need.table || !repeat.each {
            let max = locale.quantity(if need.table {
                need.max_requests()
            } else {
                repeat.max
            });
            let _ = match locale {
                Locale::En => write!(detail, "\nUp to {max} requests to this server in this run."),
                Locale::Vi => write!(
                    detail,
                    "\nTối đa {max} yêu cầu tới máy chủ này trong lượt chạy."
                ),
            };
        } else {
            let max = locale.quantity(repeat.max);
            let _ = match locale {
                Locale::En => write!(
                    detail,
                    "\nRepeats for each item, up to {max} requests in this run."
                ),
                Locale::Vi => write!(
                    detail,
                    "\nLặp lại cho từng mục, tối đa {max} yêu cầu trong lượt chạy này."
                ),
            };
        }
        if repeat.retry {
            detail.push('\n');
            detail.push_str(locale.label(Msg::Source(
                "A retry may send this request again.",
                "Khi thử lại, bước này có thể gửi lại yêu cầu.",
            )));
        }
    }
    Ok(detail)
}

pub(super) fn problem(problem: WebProblem, locale: Locale) -> String {
    use lensweft_connections::Refused;
    let (en, vi) = match problem {
        WebProblem::Refused(WebRefusal::NotConfirmed) => (
            "Start again and confirm the requests for this run.",
            "Hãy chạy lại và xác nhận các yêu cầu cho lượt chạy này.",
        ),
        WebProblem::Refused(WebRefusal::ConnectionChanged) => (
            "The connection changed. Open Saved connections, replace the sign-in value if needed, then review the run again.",
            "Kết nối đã thay đổi. Hãy mở Kết nối đã lưu, thay thông tin đăng nhập nếu cần rồi xác nhận lại lượt chạy.",
        ),
        WebProblem::Refused(WebRefusal::NoConnection) => (
            "Choose a saved connection for this server or replace its sign-in value.",
            "Hãy chọn kết nối đã lưu cho máy chủ này hoặc thay thông tin đăng nhập.",
        ),
        WebProblem::Refused(WebRefusal::TooManyRequestsEnding)
        | WebProblem::Failed(WebError::TooManyRequestsEnding) => (
            "Too many requests are still ending. Wait a moment, then start a new run.",
            "Quá nhiều yêu cầu vẫn đang kết thúc. Hãy chờ một lát rồi chạy lại.",
        ),
        WebProblem::Address | WebProblem::Failed(WebError::Refused(Refused::Address)) => (
            "Use an HTTPS server and a path that starts with /.",
            "Hãy dùng máy chủ HTTPS và đường dẫn bắt đầu bằng /.",
        ),
        WebProblem::Failed(WebError::Refused(Refused::OtherHost)) => (
            "Choose a connection saved for this exact server.",
            "Hãy chọn kết nối đã lưu cho đúng máy chủ này.",
        ),
        WebProblem::Failed(WebError::Refused(Refused::Secret)) => (
            "Replace the sign-in value with one the service accepts.",
            "Hãy thay thông tin đăng nhập bằng giá trị dịch vụ chấp nhận.",
        ),
        WebProblem::Failed(WebError::NoSuchHost) => (
            "The server name could not be found. Check its spelling and your network.",
            "Không tìm thấy tên máy chủ. Hãy kiểm tra chính tả và mạng.",
        ),
        WebProblem::Failed(WebError::NoConnection) => (
            "The server could not be reached. Check your network and the server.",
            "Không kết nối được máy chủ. Hãy kiểm tra mạng và máy chủ.",
        ),
        WebProblem::Failed(WebError::Certificate) => (
            "Check the server name and ask its operator to fix its HTTPS certificate.",
            "Hãy kiểm tra tên máy chủ và nhờ người vận hành sửa chứng chỉ HTTPS.",
        ),
        WebProblem::Failed(WebError::ClientCertificate) => (
            "Use an endpoint that does not require a client certificate.",
            "Hãy dùng địa chỉ không yêu cầu chứng chỉ máy khách.",
        ),
        WebProblem::Failed(WebError::TimedOut) => (
            "The request timed out. Try again or raise the step’s timeout.",
            "Yêu cầu hết thời gian chờ. Hãy thử lại hoặc tăng thời gian chờ của bước.",
        ),
        WebProblem::Failed(WebError::TooLarge) => (
            "Ask the server for fewer rows or a smaller response.",
            "Hãy yêu cầu máy chủ trả về ít dòng hơn hoặc phản hồi nhỏ hơn.",
        ),
        WebProblem::Failed(WebError::UnknownEnd) => (
            "Ask the server operator to send a response with a clear end.",
            "Hãy nhờ người vận hành gửi phản hồi có điểm kết thúc rõ ràng.",
        ),
        WebProblem::Failed(WebError::Packed) => (
            "Ask the server operator to send an uncompressed response.",
            "Hãy nhờ người vận hành gửi phản hồi không nén.",
        ),
        WebProblem::Failed(WebError::Stopped) => (
            "The request was stopped. Start a new run to try again.",
            "Yêu cầu đã dừng. Hãy bắt đầu lượt chạy mới để thử lại.",
        ),
        WebProblem::Failed(WebError::System(_)) => (
            "Windows could not complete the request. Check the network and try again.",
            "Windows không hoàn tất được yêu cầu. Hãy kiểm tra mạng và thử lại.",
        ),
        WebProblem::NotText => (
            "Ask the server for text or JSON with a valid character encoding.",
            "Hãy yêu cầu máy chủ trả về văn bản hoặc JSON với bảng mã hợp lệ.",
        ),
        WebProblem::JsonList => (
            "The response is invalid JSON or the list path does not select an array.",
            "Phản hồi là JSON không hợp lệ hoặc đường dẫn danh sách không chọn một mảng.",
        ),
        WebProblem::IncompletePage(status) => {
            return match locale {
                Locale::En => {
                    format!("HTTP {status} does not establish a complete page. Expected HTTP 200.")
                }
                Locale::Vi => format!("HTTP {status} không xác nhận trang đầy đủ. Cần HTTP 200."),
            };
        }
        WebProblem::RepeatedPage => (
            "The server repeated a page. Check whether it uses the configured paging parameter.",
            "Máy chủ lặp lại một trang. Kiểm tra máy chủ có dùng tham số phân trang đã cấu hình không.",
        ),
        WebProblem::PageSize => (
            "The response has more rows than the configured full-page size.",
            "Phản hồi có nhiều dòng hơn số dòng đã đặt cho một trang đầy.",
        ),
        WebProblem::PageLimit => (
            "Reached the request limit before the end of the list. No table was produced.",
            "Đã đến giới hạn yêu cầu trước khi hết danh sách. Chưa tạo bảng.",
        ),
        WebProblem::RowLimit => (
            "The response exceeds the row limit. No table was produced.",
            "Phản hồi vượt giới hạn số dòng. Chưa tạo bảng.",
        ),
        WebProblem::Status(status) => {
            return match locale {
                Locale::En => {
                    format!("The server returned HTTP {status}. Check the path and the connection.")
                }
                Locale::Vi => {
                    format!("Máy chủ trả về HTTP {status}. Hãy kiểm tra đường dẫn và kết nối.")
                }
            };
        }
    };
    locale.label(Msg::Source(en, vi)).to_owned()
}
