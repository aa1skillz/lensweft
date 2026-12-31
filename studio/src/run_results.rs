//! The words for a run that ended and what the user gave it. `results` shows
//! them.
use super::{file_form, run_rows, table_form};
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
    runtime_v1::{CompareColumnProblem, Failure, RunReport, Terminal as NativeTerminal, Value},
};

/// Repeated rounds of a single writer do not make a shared output.
pub(super) fn shared_table(
    tables: &[lensweft_runtime::runtime_v1::StepTable],
    output: &lensweft_editor::Id,
) -> bool {
    let mut writers = tables.iter().filter(|table| &table.output == output);
    writers.next().is_some_and(|first| {
        first.overwritten_in_loop || writers.any(|other| other.node != first.node)
    })
}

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
    /// The same, as it was typed.
    text: String,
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
            text: {
                let mut text: String = value.chars().take(TEXT_CHARACTER_LIMIT).collect();
                if text.len() < value.len() {
                    text.push('…');
                }
                text
            },
        }
    }

    /// What was answered, when it was this one.
    pub(super) fn answer(&self, id: &lensweft_editor::Id) -> Option<&str> {
        (self.id == *id).then_some(&self.text)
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
        "What this run was given. These are not results.",
        "Những gì lượt chạy này được đưa vào. Đây không phải kết quả.",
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

/// Why the run did not come to its end. None for a run that did, or that the
/// user stopped.
pub(super) fn problem(report: &RunReport, locale: Locale) -> Option<&'static str> {
    use NativeTerminal::{Failed, Rejected};
    let (en, vi) = match report.terminal {
        NativeTerminal::WorkflowStopped
        | NativeTerminal::Succeeded
        | NativeTerminal::Stopped
        | NativeTerminal::Cancelled => {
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
    if matches!(
        report.terminal,
        NativeTerminal::Failed(Failure::MissingColumn)
    ) && let Some(column) = &report.refused_column
        && let Some((table, duplicate, problem)) = report.first_rows.compare_column_problem()
    {
        let table = file_form::variable_label_with_duplicate(table, duplicate);
        return Some(compare_column_words(&table, column, problem, locale));
    }
    let detail = advice(report.terminal, locale)?;
    if let NativeTerminal::Failed(Failure::Web(_)) = report.terminal
        && let Some(lensweft_runtime::runtime_v1::Phase::WebPage { number, .. }) =
            report.events.last().map(|event| event.phase)
    {
        return Some(match locale {
            Locale::En => format!("Request {number}. {detail}"),
            Locale::Vi => format!("Yêu cầu {number}. {detail}"),
        });
    }
    Some(detail)
}

/// What to do about a step that the run would refuse.
pub(super) fn refused_advice(failure: Failure, locale: Locale) -> Option<String> {
    advice(NativeTerminal::Rejected(failure), locale)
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
pub(crate) fn readable(text: &str) -> String {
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
                    "A comma makes one column of this file. Choose {suggested} in Separator and run again. If one column is right, choose Comma there."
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
                    "The row at line {line} of this CSV file has {cells} cells, and the first row has {expected}. Correct that line, or check the separator."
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
            "This cannot be opened safely. Choose an existing file or folder on a local disk, not a link, a whole drive, a network path or a short name such as PROGRA~1.",
            "Không thể mở một cách an toàn. Hãy chọn tệp hoặc thư mục có sẵn trên ổ đĩa cục bộ, không phải liên kết, cả ổ đĩa, đường dẫn mạng hay tên rút gọn như PROGRA~1.",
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

/// The values of a key in quotes, each its own: “A, B” + “C” is another key
/// than “A” + “B, C”.
pub(super) fn quoted_key(parts: &[String]) -> String {
    let quoted: Vec<_> = parts
        .iter()
        .map(|part| {
            use std::fmt::Write as _;
            let mut shown = String::from("“");
            for ch in part.chars() {
                if crate::value_preview::unsafe_format(ch)
                    || (ch != ' ' && ch.is_whitespace())
                    || matches!(
                        ch,
                        '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
                    )
                {
                    let _ = write!(shown, "[U+{:04X}]", u32::from(ch));
                } else {
                    shown.push(ch);
                }
            }
            shown.push('”');
            shown
        })
        .collect();
    quoted.join(" + ")
}

pub(super) fn duplicate_keys(
    rows: &lensweft_runtime::runtime_v1::DuplicateKeyRows,
    locale: Locale,
) -> String {
    let row = locale.label(Msg::Source("row", "hàng"));
    let line = rows.lines.map(|line| locale.quantity(line));
    let mut parts = rows.keys.clone();
    let [first, second] = &mut parts;
    let nfc = icu_normalizer::ComposingNormalizer::new_nfc();
    for (left, right) in first.iter_mut().zip(second) {
        if left != right && nfc.normalize(left) == nfc.normalize(right) {
            let prefix = left
                .chars()
                .zip(right.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let ends = [left.as_str(), right.as_str()].map(|part| {
                part.char_indices()
                    .nth(prefix)
                    .map_or(part.len(), |(offset, _)| offset)
            });
            let suffix = left[ends[0]..]
                .chars()
                .rev()
                .zip(right[ends[1]..].chars().rev())
                .take_while(|(a, b)| a == b)
                .count();
            for (part, start) in [(left, ends[0]), (right, ends[1])] {
                use std::fmt::Write as _;
                let end = if suffix == 0 {
                    part.len()
                } else {
                    part.char_indices().rev().nth(suffix - 1).unwrap().0
                };
                let mut shown = part[..start].to_owned();
                for ch in part[start..end].chars() {
                    let _ = write!(shown, "[U+{:04X}]", u32::from(ch));
                }
                shown.push_str(&part[end..]);
                *part = shown;
            }
        }
    }
    let [first, second] = parts.each_ref().map(|key| quoted_key(key));
    if first == second {
        return match locale {
            Locale::En => format!("{first} (rows {} and {})", line[0], line[1]),
            Locale::Vi => format!("{first} (hàng {} và {})", line[0], line[1]),
        };
    }
    format!("{first} ({row} {}) / {second} ({row} {})", line[0], line[1])
}

/// Why a comparison stopped, with the rows to look for.
pub(super) fn repeated_key_words(
    table: &str,
    columns: &[&str],
    key: &str,
    locale: Locale,
) -> String {
    let columns: Vec<_> = columns.iter().map(|name| excerpt(name, false)).collect();
    let what = match (columns.is_empty(), locale) {
        (true, Locale::En) => "key".into(),
        (true, Locale::Vi) => "khóa".into(),
        (false, _) => columns.join(" + "),
    };
    match locale {
        Locale::En => format!(
            "{table} has the same {what} in more than one row: {key}. Compare tables needs each {what} once. Correct the file, or add another match column in the step."
        ),
        Locale::Vi => format!(
            "{table} có nhiều hàng trùng {what}: {key}. So sánh bảng cần mỗi {what} chỉ có một hàng. Hãy sửa tệp, hoặc thêm một cột ghép trong bước."
        ),
    }
}

/// The run does not say which rows a join found.
pub(super) fn repeated_join_key(both: bool, locale: Locale) -> String {
    let words = match both {
        false => Msg::Source(
            "The second table has the same key in more than one row, and Join tables needs each key once there. Correct the file, or choose in the step what happens with such rows.",
            "Bảng thứ hai có nhiều hàng trùng khóa, mà Nối bảng cần mỗi khóa chỉ có một hàng ở đó. Hãy sửa tệp, hoặc chọn trong bước cách xử lý các hàng như vậy.",
        ),
        true => Msg::Source(
            "One of the tables has the same key in more than one row, and this Join needs each key once in both. Correct the file.",
            "Một trong hai bảng có nhiều hàng trùng khóa, mà bước Nối bảng này cần mỗi khóa chỉ có một hàng ở cả hai bảng. Hãy sửa tệp.",
        ),
    };
    locale.label(words).to_owned()
}

pub(super) fn compare_column_words(
    table: &str,
    column: &str,
    problem: CompareColumnProblem,
    locale: Locale,
) -> String {
    let table = excerpt(table, false);
    let column = excerpt(column, false);
    let reason = match (problem, locale) {
        (CompareColumnProblem::Missing, Locale::En) => {
            format!("“{table}” has no column named “{column}”.")
        }
        (CompareColumnProblem::Missing, Locale::Vi) => {
            format!("Bảng “{table}” không có cột “{column}”.")
        }
        (CompareColumnProblem::Ambiguous, Locale::En) => {
            format!("“{table}” has more than one column named “{column}”.")
        }
        (CompareColumnProblem::Ambiguous, Locale::Vi) => {
            format!("Bảng “{table}” có nhiều cột tên “{column}”.")
        }
        (CompareColumnProblem::Format(format), _) => {
            let how = table_form::reading_words(format, locale);
            return match locale {
                Locale::En => format!(
                    "Column “{column}” in “{table}” cannot be read {how}. Choose a different format for this column in the step, or correct the data that feeds the table."
                ),
                Locale::Vi => format!(
                    "Không đọc được cột “{column}” trong bảng “{table}” {how}. Hãy chọn định dạng khác cho cột trong bước này hoặc sửa dữ liệu đưa vào bảng."
                ),
            };
        }
    };
    let fix = label(
        locale,
        "Correct the file header or choose another column in the step.",
        "Sửa dòng tiêu đề của tệp hoặc chọn cột khác trong bước này.",
    );
    format!("{reason} {fix}")
}

/// What to change after a file or table step refused its data.
pub(super) fn data_message(failure: Failure, locale: Locale) -> Option<String> {
    let text = match failure {
        Failure::File(error) => return Some(file_message(error, locale)),
        Failure::OverLimit(excess) => return Some(excess_message(excess, locale)),
        Failure::Web(problem) => return Some(super::web_run::problem(problem, locale)),
        Failure::NoScripts => label(
            locale,
            "This computer did not let Studio start its JavaScript part. Restart Studio, then run again.",
            "Máy này không cho Studio khởi động phần chạy JavaScript. Hãy mở lại Studio rồi chạy lại.",
        ),
        Failure::UnknownColumn => label(
            locale,
            "This step was saved without the names of its columns. Define the columns of its table, then choose them in the step again.",
            "Bước này được lưu mà không có tên cột. Hãy khai báo cột của bảng rồi chọn lại cột trong bước.",
        ),
        Failure::MissingColumn => label(
            locale,
            "The table has no matching column. Choose the right file, correct its header, or change the column in the step.",
            "Bảng không có cột phù hợp. Hãy chọn đúng tệp, sửa dòng tiêu đề hoặc đổi cột trong bước.",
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
            "The same key is in several rows of one table. Compare tables needs each key once in both tables. Join tables needs it once in its second table; an older Join, in both. Remove the duplicates there, or change the step.",
            "Một bảng có cùng một khoá ở nhiều dòng. So sánh bảng cần mỗi khoá một lần ở cả hai bảng. Ghép bảng cần một lần ở bảng thứ hai; bước Ghép bảng kiểu cũ cần ở cả hai bảng. Hãy bỏ trùng ở đó, hoặc đổi cài đặt của bước.",
        ),
        Failure::UnsupportedOption("encoding") => label(
            locale,
            "Choose one of the listed encodings in Encoding. This version reads no other.",
            "Hãy chọn một bảng mã có trong mục Bảng mã. Phiên bản này chưa đọc bảng mã khác.",
        ),
        Failure::UnsupportedOption("delimiter") => label(
            locale,
            "Choose one of the listed separators in Separator. This version reads no other.",
            "Hãy chọn một dấu có trong mục Dấu phân cách. Phiên bản này chưa đọc dấu phân cách khác.",
        ),
        Failure::UnsupportedOption("sheet") => label(
            locale,
            "Type the sheet name in the step. This version does not take it from a data item.",
            "Nhập tên trang trực tiếp trong bước. Phiên bản này chưa lấy tên trang từ mục dữ liệu.",
        ),
        Failure::UnsupportedOption("range") => label(
            locale,
            "Type Range as cells, such as A1:D20, or whole columns, such as A:D, or clear it. This version does not take it from a data item.",
            "Nhập Range theo ô, ví dụ A1:D20, hoặc cả cột, ví dụ A:D, hoặc để trống. Phiên bản này chưa lấy Range từ mục dữ liệu.",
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
    fn unreadable_compare_format_names_the_column_table_and_fix_in_both_languages() {
        use super::{CompareColumnProblem, Locale, compare_column_words};
        use lensweft_editor::workflow::typed_table::CellCompare;

        let problem = CompareColumnProblem::Format(CellCompare::Text { ignore_case: false });
        assert_eq!(
            compare_column_words("Counted", "amount", problem, Locale::En),
            "Column “amount” in “Counted” cannot be read as text. Choose a different format for this column in the step, or correct the data that feeds the table."
        );
        assert_eq!(
            compare_column_words("Counted", "amount", problem, Locale::Vi),
            "Không đọc được cột “amount” trong bảng “Counted” dạng văn bản. Hãy chọn định dạng khác cho cột trong bước này hoặc sửa dữ liệu đưa vào bảng."
        );
    }

    #[test]
    fn shared_table_requires_distinct_steps_and_the_same_output() {
        use lensweft_editor::Id;
        use lensweft_runtime::runtime_v1::StepTable;
        let table = |node: &str, output: &str| StepTable {
            node: Id::new(node).unwrap(),
            output: Id::new(output).unwrap(),
            rows: 1,
            columns: 1,
            source_rows: vec![],
            right_alone: None,
            overwritten_in_loop: false,
        };
        let output = Id::new("result").unwrap();
        let mut tables = vec![
            table("a", "result"),
            table("a", "result"),
            table("b", "other"),
        ];
        assert!(!super::shared_table(&tables, &output));
        tables.push(table("b", "result"));
        assert!(super::shared_table(&tables, &output));
    }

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
                    script_problem: None,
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
}
