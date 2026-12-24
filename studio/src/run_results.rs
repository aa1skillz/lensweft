//! The words for a run that ended, what the user gave it, and the runs of this
//! session. `results` shows them.
use super::{in_memory_run::ExecutionStatus, run_rows};
use crate::{
    catalog::{Locale, Msg},
    style::{Theme, metrics},
};
use gpui::{
    AnyElement, Div, ElementId, Pixels, Role, ScrollHandle, Stateful, Window, div, point,
    prelude::*, px, rgb,
};
use lensweft_runtime::{
    ReadError,
    limits::{Excess, Quantity},
    runtime_v1::{Failure, Phase, RunReport, Terminal as NativeTerminal, Value},
};
use std::rc::Rc;

const HISTORY_LIMIT: usize = 8;
const TEXT_CHARACTER_LIMIT: usize = 160;

fn bounded_text(text: &str) -> (String, bool) {
    let mut chars = text.chars();
    let mut rendered = String::new();
    for character in chars.by_ref().take(TEXT_CHARACTER_LIMIT) {
        // A granted Text value is still data, not a control sequence or a
        // right-to-left formatting instruction for the surrounding surface.
        if character.is_control()
            || matches!(
                character,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
        {
            rendered.extend(character.escape_unicode());
        } else {
            rendered.push(character);
        }
    }
    (rendered, chars.next().is_some())
}

fn label(locale: Locale, en: &'static str, vi: &'static str) -> &'static str {
    locale.label(Msg::Source(en, vi))
}

pub(super) fn scroll_reading(scroll: &ScrollHandle, key: &str, w: &mut Window) -> bool {
    let span = scroll.bounds().size.height;
    let max = scroll.max_offset().y;
    let offset = scroll.offset();
    let page = (span - px(metrics::BUTTON)).max(px(metrics::BUTTON));
    let proposed: Pixels = match key {
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "home" => px(0.),
        "end" => -max,
        _ => return false,
    };
    if span > px(0.) {
        let y = proposed.clamp(-max, px(0.));
        if y != offset.y {
            scroll.set_offset(point(offset.x, y));
            w.refresh();
        }
    }
    true
}

/// The visible text is an escaped preview; `spoken` is exactly the same string
/// except for an empty value, which is named instead of rendered as quotes.
fn value_text(
    id: impl Into<ElementId>,
    preview: &crate::value_preview::Preview,
    locale: Locale,
) -> AnyElement {
    let (visible, spoken) = if preview.bytes == 0 {
        let empty = label(locale, "Empty Text value", "Giá trị Văn bản trống");
        (empty.to_owned(), empty.to_owned())
    } else {
        (preview.visible.clone(), preview.spoken.clone())
    };
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(spoken)
        .child(visible)
        .into_any_element()
}

/// Compact on screen, complete for assistive technology.
fn byte_size(id: impl Into<ElementId>, bytes: usize, locale: Locale, theme: Theme) -> AnyElement {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(utf8_caption(locale, bytes))
        .flex_none()
        .text_size(px(metrics::CAPTION))
        .text_color(rgb(theme.muted))
        .child(format!("{} B", locale.quantity(bytes)))
        .into_any_element()
}

fn clipped_note(locale: Locale, theme: Theme) -> Div {
    run_rows::note(
        theme,
        label(
            locale,
            "Preview limited to 160 characters",
            "Xem trước tối đa 160 ký tự",
        ),
    )
    .px_2()
}

fn utf8_caption(locale: Locale, bytes: usize) -> String {
    format!(
        "{} {} (UTF-8)",
        locale.quantity(bytes),
        label(locale, "bytes", "byte")
    )
}

/// Bounded Studio-owned display receipt of the actual input passed to the
/// coordinator. This is not a Runtime output, grant, raw-value store or
/// clipboard source. Payloads are discarded with the exact run visit.
pub(super) struct SentInput {
    id: lensweft_editor::Id,
    name: String,
    kind: &'static str,
    preview: crate::value_preview::Preview,
}

impl SentInput {
    pub(super) fn capture(
        id: lensweft_editor::Id,
        name: &str,
        kind: &'static str,
        value: &str,
    ) -> Self {
        let (name, _) = bounded_text(name);
        Self {
            id,
            name,
            kind,
            preview: crate::value_preview::preview_text(value, TEXT_CHARACTER_LIMIT),
        }
    }
}

pub(super) fn render_sent_inputs(
    inputs: &[SentInput],
    visible: bool,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let title = label(
        locale,
        "Inputs sent to the run",
        "Đầu vào đã gửi cho lượt chạy",
    );
    let boundary = label(
        locale,
        "What you entered for this run. These are not results.",
        "Giá trị bạn nhập cho lượt chạy này. Đây không phải kết quả.",
    );
    let mut group = div()
        .id("run-results-sent-inputs")
        .debug_selector(|| "run-results-sent-inputs".into())
        .role(Role::List)
        .aria_label(title)
        .aria_description(boundary)
        .flex()
        .flex_col()
        .min_w_0()
        .child(run_rows::heading(theme, title, None));
    if !visible {
        return group.child(
            div()
                .id("run-results-sent-inputs-withheld")
                .role(Role::Status)
                .px_2()
                .text_color(rgb(theme.muted))
                .child(label(
                    locale,
                    "Submitted input previews withheld",
                    "Đã ẩn bản xem trước đầu vào đã gửi",
                )),
        );
    }
    if inputs.is_empty() {
        return group.child(
            div()
                .id("run-results-sent-inputs-empty")
                .role(Role::Status)
                .px_2()
                .text_color(rgb(theme.muted))
                .child(label(
                    locale,
                    "No workflow Inputs were sent",
                    "Không gửi đầu vào quy trình nào",
                )),
        );
    }
    for input in inputs {
        let id = input.id.as_str();
        let selector = format!("run-results-input-{id}");
        group = group
            .child(
                run_rows::ValueRow {
                    selector: selector.clone(),
                    caption: input.name.clone(),
                    id: id.to_owned(),
                    kind: input.kind,
                    value: value_text(
                        format!("run-results-input-preview-{id}"),
                        &input.preview,
                        locale,
                    ),
                    size: Some(byte_size(
                        format!("run-results-input-bytes-{id}"),
                        input.preview.bytes,
                        locale,
                        theme,
                    )),
                    state: (label(locale, "Sent", "Đã gửi"), theme.muted),
                }
                .view(theme, selector),
            )
            .when(input.preview.truncated, |group| {
                group.child(clipped_note(locale, theme))
            });
    }
    group
}

/// R4 session-lifetime archive of exact observed terminal metadata only.
/// No RunReport, event payload, value, duration or persistence is retained.
pub(super) struct RunHistory {
    session: Rc<()>,
    entries: Vec<AttemptMetadata>,
}

#[derive(Clone, Copy)]
struct AttemptMetadata {
    generation: u64,
    terminal: NativeTerminal,
    /// A Try went on after a failure.
    passed_errors: bool,
    stop_requested: bool,
}

impl RunHistory {
    pub(super) fn record(
        archive: &mut Option<Self>,
        session: &Rc<()>,
        report: &RunReport,
        stop_requested: bool,
    ) {
        Self::record_metadata(
            archive,
            session,
            AttemptMetadata {
                generation: report.generation,
                terminal: report.terminal,
                passed_errors: report.caught.iter().any(|caught| caught.gave_up > 0),
                stop_requested,
            },
        );
    }

    fn record_metadata(archive: &mut Option<Self>, session: &Rc<()>, entry: AttemptMetadata) {
        if archive
            .as_ref()
            .is_none_or(|a| !Rc::ptr_eq(&a.session, session))
        {
            *archive = Some(Self {
                session: session.clone(),
                entries: Vec::new(),
            });
        }
        let archive = archive.as_mut().expect("current session archive");
        if archive
            .entries
            .iter()
            .any(|previous| previous.generation == entry.generation)
        {
            return;
        }
        archive.entries.insert(0, entry);
        archive.entries.truncate(HISTORY_LIMIT);
    }

    pub(super) fn current<'a>(archive: &'a Option<Self>, session: &Rc<()>) -> Option<&'a Self> {
        archive.as_ref().filter(|a| Rc::ptr_eq(&a.session, session))
    }

    pub(super) fn to_view(archive: Option<&Self>, locale: Locale, theme: Theme) -> Stateful<Div> {
        let title = label(
            locale,
            "Recent runs · since this workflow was opened",
            "Các lượt gần đây · từ khi mở quy trình",
        );
        let mut group = div()
            .id("run-session-history")
            .debug_selector(|| "run-session-history".into())
            .role(Role::List)
            .aria_label(title)
            .aria_description(label(
                locale,
                "Only how each run ended is kept, not its time or values.",
                "Chỉ giữ cách mỗi lượt kết thúc, không giữ thời gian hay giá trị.",
            ))
            .flex()
            .flex_col()
            .min_w_0()
            .child(run_rows::heading(
                theme,
                label(
                    locale,
                    "Runs since this workflow was opened",
                    "Các lượt chạy từ khi mở quy trình",
                ),
                None,
            ));
        let entries = archive.map_or(&[][..], |a| a.entries.as_slice());
        if entries.is_empty() {
            return group.child(
                div()
                    .id("run-session-history-empty")
                    .role(Role::Status)
                    .child(label(
                        locale,
                        "No finished runs yet",
                        "Chưa có lượt chạy nào kết thúc",
                    )),
            );
        }
        for entry in entries {
            let ended = match entry.terminal {
                NativeTerminal::Succeeded if entry.stop_requested => ExecutionStatus::Stopped,
                terminal => ExecutionStatus::ended(terminal),
            };
            let (mut outcome, mut tone) = (ended.label(locale).to_owned(), ended.tone(theme));
            if entry.passed_errors && ended == ExecutionStatus::Succeeded {
                outcome = format!("{outcome}, {}", label(locale, WENT_ON.0, WENT_ON.1));
                tone = theme.warning;
            }
            let caption = format!(
                "{} {}",
                label(locale, "Run", "Lượt chạy"),
                locale.quantity(entry.generation as usize)
            );
            let selector = format!("run-history-attempt-{}", entry.generation);
            group = group.child(
                run_rows::row(selector.clone(), selector, format!("{caption}, {outcome}"))
                    .child(div().flex_1().min_w_0().whitespace_normal().child(caption))
                    .child(run_rows::badge(theme, outcome, tone)),
            );
        }
        group
    }
}

/// Why the run did not come to its end. None for a run that did, or that the
/// user stopped.
pub(super) fn problem(report: &RunReport, locale: Locale) -> Option<&'static str> {
    use NativeTerminal::{Failed, Rejected};
    let (en, vi) = match report.terminal {
        NativeTerminal::Succeeded | NativeTerminal::Stopped | NativeTerminal::Cancelled => {
            return None;
        }
        NativeTerminal::TimedOut => (
            "The run reached its time limit.",
            "Lượt chạy đã hết thời gian.",
        ),
        Failed(Failure::BusinessException) => (
            "The workflow ended itself with a business exception.",
            "Quy trình tự kết thúc bằng một ngoại lệ nghiệp vụ.",
        ),
        Rejected(Failure::StaleRevision) | Failed(Failure::StaleRevision) => (
            "The workflow changed while the run was being prepared.",
            "Quy trình đã thay đổi trong lúc chuẩn bị chạy.",
        ),
        Rejected(Failure::UnsupportedAction) | Failed(Failure::UnsupportedAction) => (
            "This version cannot run one of the steps.",
            "Phiên bản này chưa chạy được một bước.",
        ),
        Rejected(Failure::MissingValue) | Failed(Failure::MissingValue) => (
            "A value that this step needs is not there.",
            "Thiếu một giá trị mà bước này cần.",
        ),
        Rejected(_) => (
            "The check before the run found a problem. No step ran.",
            "Kiểm tra trước khi chạy phát hiện vấn đề. Chưa bước nào chạy.",
        ),
        Failed(_) => (
            "A step started and could not finish.",
            "Một bước đã bắt đầu nhưng không hoàn tất.",
        ),
    };
    Some(label(locale, en, vi))
}

/// What to do about it, where that is known.
pub(super) fn next_step(report: &RunReport, locale: Locale) -> Option<String> {
    advice(report.terminal, locale)
}

/// What to do about a failure that a Try took over.
pub(super) fn caught_advice(failure: Failure, locale: Locale) -> Option<String> {
    advice(NativeTerminal::Failed(failure), locale)
}

fn advice(terminal: NativeTerminal, locale: Locale) -> Option<String> {
    if terminal == NativeTerminal::Rejected(Failure::UnsupportedAction) {
        let words = label(
            locale,
            "Studio can save this step, but this version cannot run it. Remove it to run the rest of the workflow.",
            "Studio lưu được bước này, nhưng phiên bản này chưa chạy được. Hãy bỏ bước này để chạy phần còn lại của quy trình.",
        );
        return Some(words.to_owned());
    }
    let words = match terminal {
        NativeTerminal::Rejected(Failure::InvalidBinding | Failure::MissingValue) => Some(label(
            locale,
            "Check typed inputs and make sure each source is available before this step.",
            "Kiểm tra kiểu đầu vào và bảo đảm từng nguồn có trước bước này.",
        )),
        NativeTerminal::Rejected(Failure::EmptyPattern)
        | NativeTerminal::Failed(Failure::EmptyPattern) => Some(label(
            locale,
            "The text to look for is empty. Set a non-empty Find value in Replace, or a non-empty value in the rule of a Filter or an If.",
            "Đoạn chữ cần tìm đang trống. Hãy nhập giá trị Tìm không trống cho Replace, hoặc giá trị không trống cho quy tắc của Filter hay If.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("duration")) => Some(label(
            locale,
            "Use a whole number of milliseconds from 0 to 86,400,000 for Wait.",
            "Nhập số mili giây nguyên từ 0 đến 86.400.000 cho bước Chờ.",
        )),
        NativeTerminal::Rejected(Failure::WaitsTooLong) => Some(label(
            locale,
            "The waits in this workflow add up to 24 hours or more, and one run lasts at most 24 hours. Shorten or remove a Wait step.",
            "Các bước Chờ trong quy trình cộng lại từ 24 giờ trở lên, mà một lượt chạy kéo dài tối đa 24 giờ. Hãy rút ngắn hoặc xoá một bước Chờ.",
        )),
        NativeTerminal::Rejected(Failure::NoDate) => Some(label(
            locale,
            "Studio could not find out today's date here. Check the date, time and time zone in the settings of Windows, then run again.",
            "Studio không xác định được ngày hôm nay trên máy này. Hãy kiểm tra ngày giờ và múi giờ trong cài đặt Windows rồi chạy lại.",
        )),
        NativeTerminal::Rejected(Failure::NoPerson) => Some(label(
            locale,
            "This version of Studio cannot show a question while a workflow runs yet. Remove this step to run the workflow.",
            "Phiên bản Studio này chưa hiện được câu hỏi trong lúc chạy. Hãy bỏ bước này để chạy quy trình.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("timezone")) => Some(label(
            locale,
            "Clear Timezone in the rejected step. This run cannot apply a timezone.",
            "Xoá Timezone ở bước bị từ chối. Lượt chạy này chưa áp dụng được múi giờ.",
        )),
        NativeTerminal::Rejected(Failure::UnsupportedOption("locale")) => Some(label(
            locale,
            "Clear Locale in the rejected step. This run cannot apply a locale.",
            "Xoá Locale ở bước bị từ chối. Lượt chạy này chưa áp dụng được locale.",
        )),
        NativeTerminal::Rejected(Failure::Limit) | NativeTerminal::Failed(Failure::Limit) => {
            Some(label(
                locale,
                "Reduce the workflow size or the amount of data supplied to this run. A text step takes at most 8,192 bytes, and all values outside tables and files together 65,536.",
                "Giảm kích thước quy trình hoặc lượng dữ liệu đưa vào lượt chạy này. Một bước văn bản nhận tối đa 8.192 byte; mọi giá trị ngoài bảng và tệp cộng lại tối đa 65.536 byte.",
            ))
        }
        _ => None,
    };
    match (words, terminal) {
        (Some(words), _) => Some(words.to_owned()),
        (None, NativeTerminal::Rejected(failure) | NativeTerminal::Failed(failure)) => {
            data_message(failure, locale)
        }
        _ => None,
    }
}

/// One wording for the live observer and the terminal trace. A loop's own
/// event names its item number and total.
pub(super) fn phase_label(phase: Phase, locale: Locale) -> gpui::SharedString {
    match phase {
        Phase::Started => label(locale, "Started", "Đã bắt đầu"),
        Phase::Completed => label(locale, "Completed", "Đã hoàn tất"),
        Phase::Iteration { number, total } => {
            return super::loop_progress::text(&[(number, total)], locale)
                .unwrap_or_default()
                .into();
        }
        Phase::Attempt { number, total } => {
            return match locale {
                Locale::En => format!("Attempt {number} of {total}"),
                Locale::Vi => format!("Lần thử {number}/{total}"),
            }
            .into();
        }
        Phase::Selected(lensweft_editor::Branch::Try | lensweft_editor::Branch::Catch) => {
            label(locale, "Went on after an error", "Đã đi tiếp sau lỗi")
        }
        Phase::Selected(lensweft_editor::Branch::Body) => {
            label(locale, "Loop iteration", "Lượt lặp")
        }
        Phase::Selected(lensweft_editor::Branch::Then) => {
            label(locale, "Took Yes", "Đã chọn nhánh Thì")
        }
        Phase::Selected(lensweft_editor::Branch::Else) => {
            label(locale, "Took No", "Đã chọn nhánh Khác")
        }
    }
    .into()
}

/// Structured values as readable JSON. None for a scalar.
pub(super) fn structured(value: &Value) -> Option<String> {
    let text = match value {
        Value::Json(json) => serde_json::to_string_pretty(json.as_value()).expect("JSON value"),
        Value::ListText(parts) => serde_json::to_string_pretty(parts).expect("Text list"),
        Value::Record(facts) => {
            let facts: serde_json::Map<_, _> = facts
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        Value::Integer(number) => (*number).into(),
                        Value::Text(text) | Value::FilePath(text) => text.as_str().into(),
                        _ => serde_json::Value::Null,
                    };
                    ((*name).to_owned(), value)
                })
                .collect();
            serde_json::to_string_pretty(&facts).expect("file facts")
        }
        _ => return None,
    };
    Some(text)
}

/// A path, a name or a text, with every invisible sign spelled out.
pub(super) fn readable(text: &str) -> String {
    spelled(text, false)
}

/// The same inside JSON, as JSON writes such a sign.
pub(super) fn readable_json(text: &str) -> String {
    spelled(text, true)
}

/// Keep real line breaks. Formatting controls stay visible as code points:
/// JSON escapes inside structured values, the preview's chips inside Text.
fn spelled(text: &str, json: bool) -> String {
    use std::fmt::Write as _;
    let mut shown = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\n' || !crate::value_preview::unsafe_format(ch) {
            shown.push(ch);
        } else if json {
            let _ = write!(shown, "\\u{:04x}", u32::from(ch));
        } else {
            let _ = write!(shown, "[U+{:04X}]", u32::from(ch));
        }
    }
    shown
}

pub(super) fn file_message(error: ReadError, locale: Locale) -> String {
    let text = match error {
        ReadError::OverLimit(excess) => return excess_message(excess, locale),
        ReadError::Denied => label(
            locale,
            "Nobody confirmed this file for the run. Run again and choose it in Run setup.",
            "Chưa ai xác nhận tệp này cho lượt chạy. Hãy chạy lại và chọn tệp ở phần Thiết lập lượt chạy.",
        ),
        ReadError::Changed => label(
            locale,
            "The file changed while it was in use. None of it was kept. Choose it again.",
            "Tệp đã thay đổi trong lúc đang dùng. Không giữ lại nội dung nào. Hãy chọn lại tệp.",
        ),
        ReadError::TooLarge => label(
            locale,
            "This is too big for this version. A list of files can have 256 names and 8,192 bytes of paths. The data in an Excel file can unpack to 128 MB; save the sheet you need as its own file.",
            "Quá lớn đối với phiên bản này. Danh sách tệp có tối đa 256 tên và 8.192 byte đường dẫn. Dữ liệu trong tệp Excel giải nén tối đa 128 MB; hãy lưu riêng trang cần dùng thành một tệp.",
        ),
        ReadError::OutsideFolder => label(
            locale,
            "The path is outside the folder you chose for this step. Nothing was read. Choose a folder that contains it, or correct the path.",
            "Đường dẫn nằm ngoài thư mục bạn đã chọn cho bước này. Chưa đọc gì. Hãy chọn thư mục chứa nó hoặc sửa lại đường dẫn.",
        ),
        ReadError::InUse => label(
            locale,
            "Another program has the file open. Close it there, then try again.",
            "Tệp đang mở trong chương trình khác. Hãy đóng tệp ở đó rồi thử lại.",
        ),
        ReadError::InvalidName => label(
            locale,
            "A file in this folder has a name that is not valid text, so the list would be incomplete. Rename that file, then try again.",
            "Một tệp trong thư mục có tên không phải văn bản hợp lệ nên danh sách sẽ bị thiếu. Hãy đổi tên tệp đó rồi thử lại.",
        ),
        ReadError::InvalidEncoding { byte } => {
            let position = locale.quantity(byte + 1);
            return match locale {
                Locale::En => format!(
                    "The text cannot be read at byte {position}. Check the Encoding setting."
                ),
                Locale::Vi => {
                    format!("Không thể đọc văn bản tại byte {position}. Hãy kiểm tra mục Bảng mã.")
                }
            };
        }
        ReadError::EncodingMark => label(
            locale,
            "The file’s byte-order mark does not match the selected encoding, or is missing from a UTF-16 file. Check the Encoding setting.",
            "Dấu thứ tự byte không khớp với bảng mã đã chọn hoặc bị thiếu trong tệp UTF-16. Hãy kiểm tra mục Bảng mã.",
        ),
        ReadError::InvalidUtf8 => label(
            locale,
            "The file is not UTF-8 text. Save it as UTF-8, then try again.",
            "Tệp không phải văn bản UTF-8. Hãy lưu lại dạng UTF-8 rồi thử lại.",
        ),
        ReadError::CsvDelimiter(delimiter) => {
            let suggested = super::file_form::csv_delimiter_label(delimiter, locale);
            return match locale {
                Locale::En => format!(
                    "A comma makes one column of this file. Choose {suggested} in Delimiter and run again. If one column is right, choose Comma there."
                ),
                Locale::Vi => format!(
                    "Dấu phẩy chỉ tạo một cột từ tệp này. Hãy chọn {suggested} trong mục Dấu phân cách rồi chạy lại. Nếu một cột là đúng, hãy chọn dấu phẩy ở đó."
                ),
            };
        }
        ReadError::InvalidCsv => label(
            locale,
            "The file is not a valid CSV table. Check that it is not empty and that each quote is closed.",
            "Tệp không phải bảng CSV hợp lệ. Kiểm tra tệp không trống và mọi dấu nháy đều được đóng.",
        ),
        ReadError::CsvRow {
            line,
            cells,
            expected,
        } => {
            return match locale {
                Locale::En => format!(
                    "The row at line {line} of this CSV file has {cells} cells, and the first row has {expected}. Correct that line, or check the delimiter."
                ),
                Locale::Vi => format!(
                    "Dòng {line} của tệp CSV này có {cells} ô, còn dòng đầu có {expected} ô. Hãy sửa dòng đó, hoặc kiểm tra dấu phân cách."
                ),
            };
        }
        ReadError::CsvColumnName { column } => {
            return match locale {
                Locale::En => format!(
                    "Column {column} of this CSV file has no name, or the name of an earlier column. Give each column its own name in the first row."
                ),
                Locale::Vi => format!(
                    "Cột {column} của tệp CSV này không có tên, hoặc trùng tên một cột trước đó. Hãy đặt cho mỗi cột một tên riêng ở dòng đầu."
                ),
            };
        }
        ReadError::InvalidWorkbook => label(
            locale,
            "The file is not an .xlsx or .xls workbook that this version can read. It may be damaged or have a password.",
            "Tệp không phải sổ tính .xlsx hoặc .xls mà phiên bản này đọc được. Tệp có thể bị hỏng hoặc có mật khẩu.",
        ),
        ReadError::UnknownStructure => label(
            locale,
            "This workbook has a structure Excel does not write, so none of it was used. Open it in Excel, save it as a new .xlsx file, then choose that file.",
            "Sổ tính này có cấu trúc mà Excel không ghi ra nên không dùng nội dung nào. Hãy mở bằng Excel, lưu thành tệp .xlsx mới rồi chọn tệp đó.",
        ),
        ReadError::MissingSheet => label(
            locale,
            "The workbook has no sheet with this exact name. Compare Sheet in the step with the tabs in the file, including upper and lower case.",
            "Sổ tính không có trang nào mang đúng tên này. Hãy so Sheet trong bước với các thẻ trang trong tệp, kể cả chữ hoa và chữ thường.",
        ),
        ReadError::InvalidHeader => label(
            locale,
            "The first row to read must name every column, each name once. Correct the header, or enter a Range that starts at it.",
            "Dòng đầu tiên cần đọc phải đặt tên cho mọi cột, mỗi tên một lần. Hãy sửa dòng tiêu đề hoặc nhập Range bắt đầu từ dòng đó.",
        ),
        ReadError::Wait(_) => label(
            locale,
            "Opening the file took too long. Try again.",
            "Mở tệp mất quá nhiều thời gian. Hãy thử lại.",
        ),
        ReadError::UnverifiedPath
        | ReadError::InvalidBinding
        | ReadError::Unsupported
        | ReadError::Occupied => label(
            locale,
            "This cannot be opened safely. Choose an existing file or folder on a local disk, not a link, a whole drive or a network path.",
            "Không thể mở một cách an toàn. Hãy chọn tệp hoặc thư mục có sẵn trên ổ đĩa cục bộ, không phải liên kết, cả ổ đĩa hay đường dẫn mạng.",
        ),
    };
    text.to_owned()
}

/// What there is too much of, how much, and how much is allowed.
fn excess_message(excess: Excess, locale: Locale) -> String {
    let number = |value: u64| locale.quantity(usize::try_from(value).unwrap_or(usize::MAX));
    let (found, limit) = (number(excess.found), number(excess.limit));
    match (excess.what, locale) {
        (Quantity::DecodedBytes, Locale::En) => format!(
            "The decoded text has {found} bytes. This step reads at most {limit}. Split the file into smaller ones."
        ),
        (Quantity::DecodedBytes, Locale::Vi) => format!(
            "Văn bản sau giải mã có {found} byte. Bước này đọc tối đa {limit} byte. Hãy chia thành các tệp nhỏ hơn."
        ),
        (Quantity::FileBytes, Locale::En) => format!(
            "The file has {found} bytes. This step reads at most {limit}. Split the file into smaller ones."
        ),
        (Quantity::FileBytes, Locale::Vi) => format!(
            "Tệp có {found} byte. Bước này đọc tối đa {limit} byte. Hãy chia thành các tệp nhỏ hơn."
        ),
        (Quantity::TableColumns, Locale::En) => format!(
            "The table has {found} columns. One table can have at most {limit}. Remove columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableColumns, Locale::Vi) => format!(
            "Bảng có {found} cột. Một bảng có tối đa {limit} cột. Hãy bớt cột; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::TableCells, Locale::En) => format!(
            "The table would have {found} cells, empty ones included. One table can have at most {limit}. Use fewer rows or columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableCells, Locale::Vi) => format!(
            "Bảng sẽ có {found} ô, tính cả ô trống. Một bảng có tối đa {limit} ô. Hãy dùng ít dòng hoặc cột hơn; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::TableText, Locale::En) => format!(
            "The cells of the table would hold {found} bytes of text. One table can hold at most {limit}. Use fewer rows or columns; for an Excel file, enter a smaller Range."
        ),
        (Quantity::TableText, Locale::Vi) => format!(
            "Các ô của bảng sẽ chứa {found} byte văn bản. Một bảng chứa tối đa {limit} byte. Hãy dùng ít dòng hoặc cột hơn; với tệp Excel, hãy nhập Range nhỏ hơn."
        ),
        (Quantity::RunData, Locale::En) => format!(
            "The files and tables of this run need about {found} bytes of memory. One run can use at most {limit}. Use smaller files or fewer steps that read files or make tables."
        ),
        (Quantity::RunData, Locale::Vi) => format!(
            "Các tệp và bảng của lượt chạy này cần khoảng {found} byte bộ nhớ. Một lượt chạy dùng tối đa {limit} byte. Hãy dùng tệp nhỏ hơn hoặc bớt bước đọc tệp hay tạo bảng."
        ),
    }
}

/// What to change after a file or table step refused its data.
pub(super) fn data_message(failure: Failure, locale: Locale) -> Option<String> {
    let text = match failure {
        Failure::File(error) => return Some(file_message(error, locale)),
        Failure::OverLimit(excess) => return Some(excess_message(excess, locale)),
        Failure::UnknownColumn => label(
            locale,
            "This step was saved without the names of its columns. Define the columns of its table, then choose them in the step again.",
            "Bước này được lưu mà không có tên cột. Hãy khai báo cột của bảng rồi chọn lại cột trong bước.",
        ),
        Failure::MissingColumn => label(
            locale,
            "The table has no text column with exactly the name this step uses. Choose the right file, correct its header, or change the column in the step.",
            "Bảng không có cột văn bản mang đúng tên mà bước này dùng. Hãy chọn đúng tệp, sửa dòng tiêu đề hoặc đổi cột trong bước.",
        ),
        Failure::UnfitCell => label(
            locale,
            "A column of a calculation has a cell that is not such a number or date, or a calculation would divide by a zero in it. Correct the cell, change how the step reads the column, or let the step pass over such cells.",
            "Một cột dùng để tính có ô không phải số hoặc ngày theo kiểu đã chọn, hoặc phép tính sẽ chia cho số 0 trong ô đó. Hãy sửa ô đó, đổi cách đọc cột, hoặc cho bước bỏ qua các ô như vậy.",
        ),
        Failure::ZeroDivisor => label(
            locale,
            "A calculation in this step would divide by zero. Give the value another number, or let the step leave such cells empty.",
            "Một phép tính trong bước này sẽ chia cho 0. Hãy đổi giá trị đó, hoặc cho bước để trống các ô như vậy.",
        ),
        Failure::OutOfRange => label(
            locale,
            "The formula of this step gives a number or a date that is too large or too small. Check its values.",
            "Công thức của bước này cho ra số hoặc ngày quá lớn hoặc quá nhỏ. Hãy kiểm tra các giá trị trong đó.",
        ),
        Failure::NotRepeatable => label(
            locale,
            "This step cannot be tried again by itself. Take it out of Try, or let Try run once.",
            "Bước này không thể tự chạy lại. Hãy đưa bước ra khỏi Thử, hoặc để Thử chạy một lần.",
        ),
        Failure::NoRow => label(
            locale,
            "No row of the table fits the rules of this step. Check the value it looks for, or let the step give another text when there is no such row.",
            "Không có dòng nào của bảng khớp quy tắc của bước này. Hãy kiểm tra giá trị cần tìm, hoặc cho bước trả về một văn bản khác khi không có dòng nào.",
        ),
        Failure::SeveralRows => label(
            locale,
            "More than one row of the table fits the rules of this step. Add a rule, or let the step take the first row.",
            "Có nhiều hơn một dòng của bảng khớp quy tắc của bước này. Hãy thêm quy tắc, hoặc cho bước lấy dòng đầu tiên.",
        ),
        Failure::UnfitValue => label(
            locale,
            "A rule of this If reads a value as a number or a date, and it is none. Correct the value or change how the rule reads it. If only an empty value is the reason, let an earlier rule catch it: \"is not empty\" where all rules must be true, \"is empty\" where any is enough.",
            "Một quy tắc của If này đọc giá trị dưới dạng số hoặc ngày, nhưng giá trị không phải vậy. Hãy sửa giá trị hoặc đổi cách đọc trong quy tắc. Nếu chỉ do giá trị trống, hãy đặt một quy tắc lên trước: \"không trống\" khi mọi quy tắc phải đúng, \"trống\" khi chỉ cần một quy tắc đúng.",
        ),
        Failure::ColumnCollision => label(
            locale,
            "The result would have two columns with one name. In a Join, choose which columns it adds; in another step, change the name there.",
            "Kết quả sẽ có hai cột trùng tên. Với Ghép bảng, hãy chọn các cột cần thêm; với bước khác, hãy đổi tên ở đó.",
        ),
        Failure::DuplicateKey => label(
            locale,
            "Join found the same key in several rows of one table. A Join that says how it compares needs each key once in its second table; an older one, in both. Remove the duplicates there, or change the step.",
            "Ghép bảng gặp cùng một khoá ở nhiều dòng của một bảng. Bước có cài đặt cách so sánh cần mỗi khoá một lần ở bảng thứ hai; bước kiểu cũ cần ở cả hai bảng. Hãy bỏ trùng ở đó, hoặc đổi cài đặt của bước.",
        ),
        Failure::UnsupportedOption("encoding") => label(
            locale,
            "Choose one of the listed encodings in Encoding. This version reads no other.",
            "Hãy chọn một bảng mã có trong mục Bảng mã. Phiên bản này chưa đọc bảng mã khác.",
        ),
        Failure::UnsupportedOption("delimiter") => label(
            locale,
            "Choose one of the listed delimiters in Delimiter. This version reads no other.",
            "Hãy chọn một dấu có trong mục Dấu phân cách. Phiên bản này chưa đọc dấu phân cách khác.",
        ),
        Failure::UnsupportedOption("sheet") => label(
            locale,
            "Type the sheet name in the step. This version does not take it from a variable.",
            "Nhập tên trang trực tiếp trong bước. Phiên bản này chưa lấy tên trang từ biến.",
        ),
        Failure::UnsupportedOption("range") => label(
            locale,
            "Type Range as cells, such as A1:D20, or whole columns, such as A:D, or clear it. This version does not take it from a variable.",
            "Nhập Range theo ô, ví dụ A1:D20, hoặc cả cột, ví dụ A:D, hoặc để trống. Phiên bản này chưa lấy Range từ biến.",
        ),
        _ => return None,
    };
    Some(text.to_owned())
}

/// The start of a text from the run, safe to show on one line.
pub(super) fn excerpt(text: &str, cut: bool) -> String {
    let (mut shown, clipped) = bounded_text(text);
    if cut || clipped {
        shown.push('…');
    }
    shown
}

/// What a run says that did not do all of its work, beside how it ended.
pub(super) const WENT_ON: (&str, &str) = ("went on after an error", "đã đi tiếp sau lỗi");

/// What a Try did after a failure, without the step. A run that succeeded says
/// so too: it did not do all of its work.
pub(super) fn caught_outcome(
    ended: NativeTerminal,
    caught: &lensweft_runtime::runtime_v1::Caught,
    locale: Locale,
) -> &'static str {
    let (en, vi) = if caught.gave_up > 0 {
        (
            "The run went on after an error",
            "Lượt chạy đã đi tiếp sau lỗi",
        )
    } else if ended == NativeTerminal::Succeeded {
        ("Worked after trying again", "Đã chạy được sau khi thử lại")
    } else {
        // It ended before the next attempt could show anything.
        ("An attempt failed", "Có lần thử bị lỗi")
    };
    label(locale, en, vi)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_refused_failed_or_timed_out_run_is_a_problem() {
        use super::{Failure, Locale, NativeTerminal as End};
        let problem = |terminal, locale| {
            super::problem(
                &super::RunReport {
                    workflow_id: lensweft_editor::Id::new("run").unwrap(),
                    revision: 1,
                    generation: 1,
                    terminal,
                    rejected_node: None,
                    refused_file: None,
                    refused_column: None,
                    refused_variable: None,
                    events: vec![],
                    log: Default::default(),
                    business_reason: None,
                    caught: Vec::new(),
                    cells: Vec::new(),
                    tables: Vec::new(),
                    first_rows: Default::default(),
                    outputs: vec![],
                },
                locale,
            )
        };
        for locale in [Locale::En, Locale::Vi] {
            for quiet in [End::Succeeded, End::Stopped, End::Cancelled] {
                assert_eq!(problem(quiet, locale), None);
            }
            assert!(problem(End::Failed(Failure::MissingValue), locale).is_some());
            assert!(problem(End::Rejected(Failure::StaleRevision), locale).is_some());
        }
        assert_eq!(
            problem(End::TimedOut, Locale::En),
            Some("The run reached its time limit.")
        );
    }

    #[test]
    fn observed_terminal_archive_is_bounded_exact_and_session_local() {
        let session = std::rc::Rc::new(());
        let other = std::rc::Rc::new(());
        let mut archive = None;
        for generation in 1..=10 {
            super::RunHistory::record_metadata(
                &mut archive,
                &session,
                super::AttemptMetadata {
                    generation,
                    terminal: super::NativeTerminal::Succeeded,
                    passed_errors: false,
                    stop_requested: false,
                },
            );
        }
        let current = super::RunHistory::current(&archive, &session).unwrap();
        assert_eq!(
            current
                .entries
                .iter()
                .map(|entry| entry.generation)
                .collect::<Vec<_>>(),
            vec![10, 9, 8, 7, 6, 5, 4, 3]
        );
        assert!(super::RunHistory::current(&archive, &other).is_none());
        super::RunHistory::record_metadata(
            &mut archive,
            &session,
            super::AttemptMetadata {
                generation: 10,
                terminal: super::NativeTerminal::Cancelled,
                passed_errors: false,
                stop_requested: true,
            },
        );
        assert_eq!(
            super::RunHistory::current(&archive, &session)
                .unwrap()
                .entries[0]
                .terminal,
            super::NativeTerminal::Succeeded
        );
        super::RunHistory::record_metadata(
            &mut archive,
            &other,
            super::AttemptMetadata {
                generation: 11,
                terminal: super::NativeTerminal::Stopped,
                passed_errors: false,
                stop_requested: true,
            },
        );
        assert!(super::RunHistory::current(&archive, &session).is_none());
        let entries = &super::RunHistory::current(&archive, &other)
            .unwrap()
            .entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].generation, 11);
        assert_eq!(entries[0].terminal, super::NativeTerminal::Stopped);
    }
}
