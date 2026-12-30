//! The requests disclosed to the user and the host created from that same list.
use super::*;
use lensweft_connections::{Connection, SavedConnection};
use lensweft_runtime::runtime_v1::{ConfirmedWeb, RunKey, WebNeed, WebProblem, WebRefusal};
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
    connections: Vec<Connection>,
    #[cfg(test)]
    fake: Option<FakeWeb>,
}

#[cfg(test)]
#[derive(Clone)]
pub(super) struct FakeWeb {
    pub(super) store: std::sync::Arc<dyn lensweft_connections::SecretStore + Send + Sync>,
    pub(super) send: lensweft_runtime::runtime_v1::WebGet,
    pub(super) connections: Vec<SavedConnection>,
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
    ) -> Result<(Self, String), WebProblem> {
        let catalog = if needs.iter().any(|need| need.connection.is_some()) {
            studio
                .saved_web_connections()
                .map_err(|_| WebProblem::Refused(WebRefusal::NoConnection))?
        } else {
            Vec::new()
        };
        let mut connections = Vec::new();
        let draft = studio.document.editable().expect("run has a document");
        let locale = studio.locale;
        let detail = details(draft, locale, &needs, |need| {
            let Some(id) = &need.connection else {
                return Ok(locale.label(Msg::Source("No connection", "Không dùng kết nối")));
            };
            let saved = catalog
                .iter()
                .find(|saved| {
                    saved.connection().id() == id && saved.connection().host() == &need.server
                })
                .ok_or(WebRefusal::NoConnection)?;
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

fn step_in<'a>(body: &'a [Node], id: &Id, number: &mut usize) -> Option<&'a Node> {
    for node in body {
        *number += 1;
        if node.id() == id {
            return Some(node);
        }
        if let Some(found) = node.arms().find_map(|(_, arm)| step_in(arm, id, number)) {
            return Some(found);
        }
    }
    None
}

fn step(draft: &Draft, need: &WebNeed, locale: Locale) -> String {
    let mut body = draft.document().body();
    let mut places = Vec::new();
    for id in need.calls.iter().chain([&need.node]) {
        let mut number = 0;
        let Some(node) = step_in(body, id, &mut number) else {
            places.push(id.as_str().to_owned());
            break;
        };
        if let Node::Call { subflow, .. } = node
            && let Some(subflow) = draft.document().subflow(subflow)
        {
            places.push(format!(
                "{number}. {}",
                run_results::readable(&subflow.name)
            ));
            body = subflow.document.body();
        } else {
            let title = if need.calls.is_empty() {
                draft.localized_title(node, locale)
            } else {
                locale.label(REQUEST)
            };
            places.push(format!("{number}. {}", run_results::readable(title)));
        }
    }
    places.join(" / ")
}

fn details<'a>(
    draft: &Draft,
    locale: Locale,
    needs: &[WebNeed],
    mut connection_name: impl FnMut(&WebNeed) -> Result<&'a str, WebRefusal>,
) -> Result<String, WebProblem> {
    use std::fmt::Write as _;
    let mut detail = locale.label(Msg::Source(
        "Allow these GET requests for this run only. Steps in loops may send their request more than once.",
        "Cho phép các yêu cầu GET dưới đây chỉ trong lượt chạy này. Bước trong vòng lặp có thể gửi nhiều lần.",
    )).to_owned();
    let connection = locale.label(Msg::Source("Connection", "Kết nối"));
    for need in needs {
        let step = step(draft, need, locale);
        let server = &need.server;
        let name = run_results::readable(connection_name(need).map_err(WebProblem::Refused)?);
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
