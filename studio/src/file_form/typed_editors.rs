//! Native literal presentation for the existing BindingForm. Does not admit actions
//! or binding modes; the Catalog and Editor still check every transaction.

use super::*;
use lensweft_editor::{
    Date,
    workflow::{ConfirmTimeoutMillis, DurationLiteral, FilePathList, JsonLiteral, PdfPageList},
};

const BROWSER_TIMEOUT_RANGE: Msg = Msg::Source(
    "Enter a whole timeout in milliseconds from 1 to 3,600,000.",
    "Nhập thời hạn mili giây nguyên từ 1 đến 3.600.000.",
);
const BROWSER_STABILITY_RANGE: Msg = Msg::Source(
    "Enter 1 to 60,000 milliseconds of stability, or leave it blank.",
    "Nhập thời gian ổn định từ 1 đến 60.000 mili giây hoặc để trống.",
);

pub(super) fn request_input_schema_literal(value: &str) -> Result<JsonLiteral, Msg> {
    let literal = JsonLiteral::parse_with_issue(value).map_err(|issue| {
        typed_json_binding::literal_message(issue, typed_json_binding::LiteralSurface::Factory)
    })?;
    if !lensweft_editor::request_input_schema_valid(&literal) {
        return Err(Msg::Source(
            "Enter a valid input schema (version 1, 1–16 Text or Boolean fields).",
            "Nhập lược đồ hợp lệ (phiên bản 1, 1–16 trường Text hoặc Boolean).",
        ));
    }
    Ok(literal)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiteralKind {
    Text {
        required: bool,
        split_separator: bool,
    },
    Boolean,
    Date,
    Integer,
    DateAddAmount,
    DateAddUnit,
    FilePath,
    BoundedFilePath,
    ExtractJson,
    ConfirmTimeout(wait_duration_units::Unit),
    RequestInputTimeout(wait_duration_units::Unit),
    RequestInputSchema,
    WaitMilliseconds(wait_duration_units::Unit),
    PdfPages,
    PdfFolder,
    InertFolder,
    FileCollectionPaths {
        merge: bool,
    },
    BrowserTimeout {
        required: bool,
    },
}

impl LiteralKind {
    fn for_field(field: &Field) -> Option<Self> {
        use lensweft_catalog::Choices;
        if field.role != FieldRole::Input || field.choices != Choices::Unspecified {
            return None;
        }
        match field.ty {
            FieldType::Text => Some(Self::Text {
                required: field.required,
                split_separator: field.key == "delimiter" && field.required,
            }),
            FieldType::Boolean if field.key == "headless" => Some(Self::Boolean),
            FieldType::Date => Some(Self::Date),
            FieldType::Integer if super::web::field(field, "timeout") => Some(Self::Integer),
            FieldType::FilePath => Some(Self::FilePath),
            FieldType::Duration
                if lensweft_editor::workflow::browser::fields(
                    crate::catalog::BROWSER_WAIT_ID,
                    1,
                )
                .is_some_and(|fields| fields.iter().any(|row| std::ptr::eq(row, field))) =>
            {
                Some(Self::BrowserTimeout {
                    required: field.required,
                })
            }
            _ => None,
        }
    }

    fn seed(self, prior: Option<&Input>) -> String {
        match (self, prior) {
            (Self::Text { .. }, Some(Input::Text(text)))
            | (Self::FilePath, Some(Input::FilePath(text))) => text.clone(),
            (Self::Boolean, Some(Input::Boolean(value))) => value.to_string(),
            (Self::Integer, Some(Input::Integer(value))) => value.to_string(),
            (Self::Date, Some(Input::Date(date))) => date.to_string(),
            (Self::BrowserTimeout { .. }, Some(Input::Duration(duration))) => {
                duration.as_wire().to_owned()
            }
            // Variable drafts are managed separately by the parent row. Never
            // prefill a literal from a reference or a different stored type.
            _ => String::new(),
        }
    }

    fn parse(self, value: &str) -> Result<Option<Input>, Msg> {
        match self {
            Self::Text {
                split_separator: true,
                ..
            } if value.is_empty() => Err(Msg::SplitDelimiterRequired),
            Self::Text {
                required: false, ..
            } if value.is_empty() => Ok(None),
            Self::Text { .. } => Ok(Some(Input::Text(value.into()))),
            Self::Boolean => match value {
                "true" => Ok(Some(Input::Boolean(true))),
                "false" => Ok(Some(Input::Boolean(false))),
                _ => Err(Msg::Source("Enter true or false.", "Nhập true hoặc false.")),
            },
            Self::Date => Date::from_wire(value)
                .map(|date| Some(Input::Date(date)))
                .ok_or(Msg::Source(
                    "Enter a valid date in YYYY-MM-DD",
                    "Nhập ngày hợp lệ theo dạng YYYY-MM-DD",
                )),
            Self::Integer => value
                .parse::<i64>()
                .map(|n| Some(Input::Integer(n)))
                .map_err(|_| pure::INTEGER_ERROR),
            Self::DateAddAmount => {
                use lensweft_editor::numeric_draft::{
                    NumericDraft, NumericEdit, prepare_numeric_draft,
                };

                let [_, field, _, _] =
                    crate::catalog::date_add_v1_fields().ok_or(Msg::BindingUnavailable)?;
                match prepare_numeric_draft(field, NumericEdit::Literal(value)) {
                    Ok(NumericDraft::Integer(draft)) => Ok(Some(Input::Integer(draft.value()))),
                    _ => Err(Msg::Source(
                        "Enter a signed whole number without spaces or separators.",
                        "Nhập số nguyên có dấu, không dùng khoảng trắng hoặc dấu phân cách.",
                    )),
                }
            }
            Self::DateAddUnit if value == "day" => Ok(Some(Input::Text(value.into()))),
            Self::DateAddUnit => Err(Msg::Source(
                "Enter day as the unit.",
                "Nhập day cho đơn vị.",
            )),
            Self::WaitMilliseconds(unit) => unit
                .parse(value)
                .map(|duration| Some(Input::Duration(DurationLiteral::from_millis(duration))))
                .ok_or(if unit == wait_duration_units::Unit::Milliseconds {
                    Msg::Source(
                        "Enter whole milliseconds from 0 to 86,400,000.",
                        "Nhập số mili giây nguyên từ 0 đến 86.400.000.",
                    )
                } else {
                    wait_duration_units::REQUIRED
                }),
            Self::ConfirmTimeout(unit) => unit
                .parse_request(value)
                .and_then(|v| ConfirmTimeoutMillis::new(v.millis()))
                .map(|timeout| {
                    Some(Input::Duration(DurationLiteral::from_confirm_timeout(
                        timeout,
                    )))
                })
                .ok_or(match unit {
                    wait_duration_units::Unit::Milliseconds => CONFIRM_TIMEOUT_REQUIRED,
                    wait_duration_units::Unit::Seconds => Msg::Source(
                        "Enter a whole number from 1 to 86,400 seconds.",
                        "Nhập số nguyên từ 1 đến 86.400 giây.",
                    ),
                    wait_duration_units::Unit::Minutes => Msg::Source(
                        "Enter a whole number from 1 to 1,440 minutes.",
                        "Nhập số nguyên từ 1 đến 1.440 phút.",
                    ),
                    wait_duration_units::Unit::Hours => Msg::Source(
                        "Enter a whole number from 1 to 24 hours.",
                        "Nhập số nguyên từ 1 đến 24 giờ.",
                    ),
                }),
            Self::RequestInputTimeout(unit) => unit
                .parse_request(value)
                .map(|timeout| {
                    Some(Input::Duration(
                        DurationLiteral::from_request_input_timeout(timeout),
                    ))
                })
                .ok_or(if unit == wait_duration_units::Unit::Milliseconds {
                    Msg::Source(
                        "Enter a whole number from 1 to 86400000 milliseconds.",
                        "Nhập số nguyên từ 1 đến 86400000 mili giây.",
                    )
                } else {
                    wait_duration_units::REQUEST_REQUIRED
                }),
            Self::RequestInputSchema => request_input_schema_literal(value)
                .map(Input::Json)
                .map(Some),
            Self::ExtractJson => {
                typed_json_binding::literal_input(value)
                    .map(Some)
                    .map_err(|issue| {
                        typed_json_binding::literal_message(
                            issue,
                            typed_json_binding::LiteralSurface::Factory,
                        )
                    })
            }
            Self::PdfPages => pdf_page_lines(value).map(|pages| Some(Input::PdfPageList(pages))),
            Self::FileCollectionPaths { merge } => {
                let (minimum, required) = if merge {
                    (2, PDF_MERGE_FILE_LIST_REQUIRED)
                } else {
                    (1, ZIP_FILE_LIST_REQUIRED)
                };
                file_paths_from_json(value, minimum, required)
                    .map(|paths| Some(Input::FilePathList(paths)))
            }
            Self::BrowserTimeout { required: false } if value.is_empty() => Ok(None),
            Self::BrowserTimeout { required } => value
                .parse::<u32>()
                .ok()
                .filter(|ms| (1..=if required { 3_600_000 } else { 60_000 }).contains(ms))
                .and_then(|_| DurationLiteral::from_wire(value))
                .map(|duration| Some(Input::Duration(duration)))
                .ok_or(if required {
                    BROWSER_TIMEOUT_RANGE
                } else {
                    BROWSER_STABILITY_RANGE
                }),
            Self::PdfFolder if !FilePathList::valid_opaque_path_literal(value) => {
                Err(PDF_FOLDER_REQUIRED)
            }
            Self::PdfFolder => Ok(Some(Input::FolderPath(value.into()))),
            Self::BoundedFilePath if value.trim().is_empty() => Err(Msg::PathRequired),
            Self::BoundedFilePath if !FilePathList::valid_opaque_path_literal(value) => {
                Err(BOUNDED_FILE_PATH_REQUIRED)
            }
            Self::BoundedFilePath => Ok(Some(Input::FilePath(value.into()))),
            Self::InertFolder if value.trim().is_empty() => Err(Msg::Source(
                "Enter a folder path.",
                "Nhập đường dẫn thư mục.",
            )),
            Self::InertFolder => Ok(Some(Input::FolderPath(value.into()))),
            // FilePath is already authorable inert data. Keep its existing
            // blank-path guard, and do not normalize accepted paths.
            Self::FilePath if value.trim().is_empty() => Err(Msg::PathRequired),
            Self::FilePath => Ok(Some(Input::FilePath(value.into()))),
        }
    }
}

pub(super) const CONFIRM_TIMEOUT_REQUIRED: Msg = Msg::Source(
    "Enter a whole number of milliseconds from 1 to 86,400,000.",
    "Nhập số nguyên mili giây từ 1 đến 86.400.000.",
);

pub(super) const PDF_PAGE_LINES_REQUIRED: Msg = Msg::Source(
    "Enter 1–256 distinct pages from 1 to 1,000,000. Use commas or separate lines, and ranges such as 4–6.",
    "Nhập 1–256 trang khác nhau từ 1 đến 1.000.000. Dùng dấu phẩy hoặc xuống dòng, và khoảng như 4–6.",
);

const BOUNDED_FILE_PATH_REQUIRED: Msg = Msg::Source(
    "Enter a file path. A very long one does not work.",
    "Nhập đường dẫn tệp. Đường dẫn quá dài sẽ không dùng được.",
);

pub(super) const PDF_FOLDER_REQUIRED: Msg = Msg::Source(
    "Enter a folder path. A very long one does not work.",
    "Nhập đường dẫn thư mục. Đường dẫn quá dài sẽ không dùng được.",
);

/// The Editor owns typed List validation and wire. The draft also accepts ranges.
pub(super) fn pdf_page_lines(value: &str) -> Result<PdfPageList, Msg> {
    let wrong = PDF_PAGE_LINES_REQUIRED;
    if value.is_empty() || value.len() > 256 * 8 - 1 {
        return Err(wrong);
    }
    let page = |text: &str| {
        if text.is_empty()
            || text.len() > 7
            || text.starts_with('0')
            || !text.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(wrong);
        }
        text.parse::<u32>()
            .ok()
            .filter(|n| *n <= 1_000_000)
            .ok_or(wrong)
    };
    let mut pages = Vec::new();
    for line in value.split('\n') {
        let comma = line.contains(',');
        for part in line.split(',') {
            let part = if comma { part.trim() } else { part };
            let (first, last) = match part.split_once(['-', '–']) {
                Some((first, last)) => (page(first.trim())?, page(last.trim())?),
                None => {
                    let page = page(part)?;
                    (page, page)
                }
            };
            if last < first || pages.len() + (last - first) as usize >= 256 {
                return Err(wrong);
            }
            pages.extend(first..=last);
        }
    }
    PdfPageList::new(pages).ok_or(wrong)
}

pub(super) const ZIP_FILE_LIST_REQUIRED: Msg = Msg::Source(
    "Choose 1 to 128 different files.",
    "Chọn từ 1 đến 128 tệp khác nhau.",
);

pub(super) const PDF_MERGE_FILE_LIST_REQUIRED: Msg = Msg::Source(
    "Choose 2 to 128 different PDF files.",
    "Chọn từ 2 đến 128 tệp PDF khác nhau.",
);

/// Parses display notation only. Editor still owns the wire and action validation.
pub(super) fn file_paths_from_json(
    value: &str,
    minimum: usize,
    required: Msg,
) -> Result<FilePathList, Msg> {
    if value.len() > 65_536 {
        return Err(required);
    }
    let paths: Vec<String> = serde_json::from_str(value).map_err(|_| required)?;
    if paths.len() < minimum {
        return Err(required);
    }
    FilePathList::new(paths).ok_or(required)
}

pub(super) const DATE_ADD_RANGE: Msg = Msg::Source(
    "That amount would put the result outside the supported date range.",
    "Số lượng này sẽ đưa kết quả ra ngoài phạm vi ngày được hỗ trợ.",
);

pub(super) fn date_add_literal_range_invalid(
    value: Option<&Input>,
    amount: Option<&Input>,
) -> bool {
    matches!((value, amount),
        (Some(Input::Date(value)), Some(Input::Integer(amount)))
            if value.checked_add_days(*amount).is_none())
}

fn preserve_imported_empty_encoding(field: &Field, prior: Option<&Input>) -> bool {
    use lensweft_catalog::{Choices, Kind, resolve};

    if !matches!(prior, Some(Input::Text(value)) if value.is_empty()) {
        return false;
    }
    let Ok(entry) = resolve("file.read_text", Some(1)) else {
        return false;
    };
    let Kind::Action(action) = &entry.kind else {
        return false;
    };
    action.fields.iter().any(|encoding| {
        std::ptr::eq(field, encoding)
            && encoding.role == FieldRole::Input
            && encoding.key == "encoding"
            && encoding.ty == FieldType::Text
            && !encoding.required
            && encoding.choices == Choices::Unspecified
    })
}

fn parse_staged_literal(
    kind: LiteralKind,
    value: &str,
    preserve_empty: bool,
) -> Result<Option<Input>, Msg> {
    if preserve_empty && value.is_empty() {
        // Opening the imported explicit literal must not turn it into an
        // omitted input when the buffer is left as it was.
        return Ok(Some(Input::Text(String::new())));
    }
    kind.parse(value)
}

pub(super) struct LiteralEditor {
    kind: LiteralKind,
    input: Entity<TextInput>,
    preserve_empty: bool,
}

impl LiteralEditor {
    pub(super) fn watch_browser_duration(
        &self,
        cx: &mut Context<Studio>,
    ) -> Option<gpui::Subscription> {
        let kind @ LiteralKind::BrowserTimeout { required } = self.kind else {
            return None;
        };
        let range = if required {
            BROWSER_TIMEOUT_RANGE
        } else {
            BROWSER_STABILITY_RANGE
        };
        Some(cx.observe(&self.input, move |studio, changed, cx| {
            let Some(Picker {
                phase: Phase::Bindings(form),
                filter,
                error,
                ..
            }) = &mut studio.picker
            else {
                return;
            };
            if *error == Some(filter.locale.label(range))
                && form.rows.iter().any(|row| row.literal() == Some(&changed))
                && kind.parse(changed.read(cx).value()).is_ok()
            {
                *error = None;
                cx.notify();
            }
        }))
    }

    pub(super) fn pure(
        field: &'static Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if field.role != FieldRole::Input || field.choices != lensweft_catalog::Choices::Unspecified
        {
            return None;
        }
        let kind = match field.ty {
            FieldType::Date => LiteralKind::Date,
            FieldType::Integer => LiteralKind::Integer,
            FieldType::Text | FieldType::Any => LiteralKind::Text {
                required: true,
                split_separator: false,
            },
            FieldType::JSON => LiteralKind::ExtractJson,
            _ => return None,
        };
        let seed = match prior {
            Some(Input::Integer(n)) => n.to_string(),
            Some(Input::Boolean(b)) => b.to_string(),
            Some(Input::Json(json)) => json.as_value().to_string(),
            _ => kind.seed(prior),
        };
        let name = field.key;
        let input = cx.new(|cx| match kind {
            LiteralKind::Integer | LiteralKind::Date => {
                TextInput::single_line(theme, &seed, name, cx)
            }
            _ => TextInput::multiline(theme, &seed, name, name, cx),
        });
        Some(Self {
            kind,
            input,
            preserve_empty: false,
        })
    }

    pub(super) fn new(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if crate::catalog::date_add_v1_fields().is_some_and(|[_, amount, unit, _]| {
            std::ptr::eq(amount, field) || std::ptr::eq(unit, field)
        }) {
            return None;
        }
        let kind = LiteralKind::for_field(field)?;
        if matches!(kind, LiteralKind::FilePath)
            && field.key == "path"
            && let Ok(entry) = lensweft_catalog::resolve("file.read_text", Some(1))
            && let lensweft_catalog::Kind::Action(action) = &entry.kind
            && action.fields.iter().any(|path| std::ptr::eq(path, field))
        {
            // Keep pasted paths exact while fitting a one-line value in the form.
            let editor = Self::new_opaque_file_path(field, prior, theme, cx);
            editor
                .input
                .update(cx, |input, cx| input.fit_field_row(true, cx));
            return Some(editor);
        }
        let value = kind.seed(prior);
        let name = field.key;
        let input = cx.new(|cx| match kind {
            _ if super::web::field(field, "host") => {
                TextInput::new(theme, "api.example.com", name, cx).with_value(&value)
            }
            _ if super::web::field(field, "path") => {
                TextInput::new(theme, "/orders?limit=20", name, cx).with_value(&value)
            }
            _ if super::web::field(field, "timeout") => {
                TextInput::new(theme, "30", name, cx).with_value(&value)
            }
            LiteralKind::Text { required: true, .. } => {
                TextInput::multiline(theme, &value, name, name, cx)
            }
            LiteralKind::Text {
                required: false, ..
            } if lensweft_editor::excel_read_file_v1_fields()
                .is_some_and(|[_, _, range, _]| std::ptr::eq(range, field))
                || crate::catalog::system_choose_file_authoring_fields()
                    .is_some_and(|[filter, _]| std::ptr::eq(filter, field)) =>
            {
                // Opaque text: do not normalize pasted line endings or controls.
                TextInput::multiline(theme, &value, name, name, cx)
            }
            LiteralKind::FilePath
                if crate::catalog::csv_write_v1_fields()
                    .is_some_and(|[_, path, _, _]| std::ptr::eq(path, field))
                    || lensweft_editor::excel_read_file_v1_fields()
                        .is_some_and(|[path, _, _, _]| std::ptr::eq(path, field))
                    || crate::catalog::excel_create_file_v1_fields()
                        .is_some_and(|[_, path, _, _, _]| std::ptr::eq(path, field))
                    || file_transfer_field(field, 0)
                    || file_transfer_field(field, 1) =>
            {
                TextInput::multiline(theme, &value, name, name, cx)
            }
            _ => TextInput::single_line(theme, &value, name, cx),
        });
        Some(Self {
            kind,
            input,
            preserve_empty: preserve_imported_empty_encoding(field, prior),
        })
    }

    pub(super) fn new_insert_wait_milliseconds(
        field: &Field,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let canonical = crate::catalog::wait_v2_authoring_field()?;
        std::ptr::eq(canonical, field).then(|| {
            Self::wait_milliseconds_editor(
                "",
                wait_duration_units::Unit::Milliseconds,
                theme,
                locale,
                cx,
            )
        })
    }

    fn wait_milliseconds_editor(
        value: &str,
        unit: wait_duration_units::Unit,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let name = unit.field_label(locale);
        Self {
            kind: LiteralKind::WaitMilliseconds(unit),
            preserve_empty: false,
            input: cx.new(|cx| TextInput::single_line(theme, value, name, cx)),
        }
    }

    pub(super) fn display_unit(
        &self,
        profile: wait_duration_units::Profile,
    ) -> Option<wait_duration_units::Unit> {
        use wait_duration_units::Profile;
        match (self.kind, profile) {
            (LiteralKind::WaitMilliseconds(unit), Profile::WaitInsert)
            | (
                LiteralKind::RequestInputTimeout(unit) | LiteralKind::ConfirmTimeout(unit),
                Profile::RequestSaved,
            ) => Some(unit),
            _ => None,
        }
    }

    /// The same number of another unit.
    pub(super) fn with_other_unit(
        &self,
        next: wait_duration_units::Unit,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let raw = self.input.read(cx).value().to_owned();
        match self.kind {
            LiteralKind::WaitMilliseconds(_) => {
                let editor = Self::wait_milliseconds_editor(&raw, next, theme, locale, cx);
                Some(editor)
            }
            LiteralKind::RequestInputTimeout(_) | LiteralKind::ConfirmTimeout(_) => Some(Self {
                kind: if matches!(self.kind, LiteralKind::ConfirmTimeout(_)) {
                    LiteralKind::ConfirmTimeout(next)
                } else {
                    LiteralKind::RequestInputTimeout(next)
                },
                preserve_empty: false,
                input: cx.new(|cx| TextInput::single_line(theme, &raw, "timeout", cx)),
            }),
            _ => None,
        }
    }

    pub(super) fn with_display_unit(
        &self,
        profile: wait_duration_units::Profile,
        next: wait_duration_units::Unit,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        use wait_duration_units::Profile;
        let current = self.display_unit(profile)?;
        let raw = self.input.read(cx).value();
        match profile {
            Profile::WaitInsert => {
                let converted = current.change(raw, next)?;
                Some(Self::wait_milliseconds_editor(
                    &converted, next, theme, locale, cx,
                ))
            }
            Profile::RequestSaved => {
                let converted = current.change_request(raw, next)?;
                let [_, timeout, _] = crate::catalog::request_input_v2_fields()?;
                let name = next.request_label(locale).unwrap_or(timeout.key);
                Some(Self {
                    kind: if matches!(self.kind, LiteralKind::ConfirmTimeout(_)) {
                        LiteralKind::ConfirmTimeout(next)
                    } else {
                        LiteralKind::RequestInputTimeout(next)
                    },
                    preserve_empty: false,
                    input: cx.new(|cx| TextInput::single_line(theme, &converted, name, cx)),
                })
            }
        }
    }

    /// The canonical Date Format Any field has one permitted literal type.
    /// Keep its opaque Format/Locale input on the existing multiline control.
    pub(super) fn new_date_format_insert(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [value, format, optional_locale, _] = crate::catalog::date_format_v1_fields()?;
        let name = field.key;
        if std::ptr::eq(field, value) {
            return Some(Self {
                kind: LiteralKind::Date,
                preserve_empty: false,
                input: cx.new(|cx| TextInput::single_line(theme, "", name, cx)),
            });
        }
        if !std::ptr::eq(field, format) && !std::ptr::eq(field, optional_locale) {
            return None;
        }
        Some(Self {
            kind: LiteralKind::for_field(field)?,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        })
    }

    pub(super) fn new_saved_date_format_value(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [canonical, _, _, _] = crate::catalog::date_format_v1_fields()?;
        if !std::ptr::eq(field, canonical) || !matches!(prior, Some(Input::Date(_))) {
            return None;
        }
        let kind = LiteralKind::Date;
        let value = kind.seed(prior);
        let name = field.key;
        Some(Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::single_line(theme, &value, name, cx)),
        })
    }

    /// Exact Set Variable Text literal editor; no generic Any binding.
    pub(super) fn new_set_variable_text_literal(
        field: &Field,
        value: &str,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [input, _] = lensweft_editor::set_variable_text_fields()?;
        if !std::ptr::eq(input, field) {
            return None;
        }
        let name = field.key;
        Some(Self {
            kind: LiteralKind::Text {
                required: true,
                split_separator: false,
            },
            preserve_empty: false,
            input: cx.new(|cx| {
                let mut input = TextInput::multiline(theme, value, name, name, cx);
                input.enable_logical_line_navigation();
                input
            }),
        })
    }

    /// Only the exact Date Add Insert caller uses these two fresh literal controls.
    pub(super) fn new_date_add_insert(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [_, amount, unit, _] = crate::catalog::date_add_v1_fields()?;
        let kind = if std::ptr::eq(field, amount) {
            LiteralKind::DateAddAmount
        } else if std::ptr::eq(field, unit) {
            LiteralKind::DateAddUnit
        } else {
            return None;
        };
        let name = field.key;
        Some(Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::single_line(theme, "", name, cx)),
        })
    }

    /// The shared lossless FilePath editor remains an inert text buffer.
    pub(super) fn new_opaque_file_path(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Self {
        let kind = LiteralKind::FilePath;
        let value = kind.seed(prior);
        let name = field.key;
        Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, &value, name, name, cx)),
        }
    }

    pub(super) fn new_csv_path(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        let kind = LiteralKind::FilePath;
        let value = kind.seed(prior);
        let name = field.key;
        Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::file_path(theme, &value, name, window, cx)),
        }
    }

    /// Preserve an already-authored Write Text target as opaque text; no chooser.
    pub(super) fn new_saved_file_write_text_path(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [path, _, _, _, _] = lensweft_editor::file_write_text_authoring_fields()?;
        if !std::ptr::eq(field, path) {
            return None;
        }
        Some(Self::new_opaque_file_path(field, prior, theme, cx))
    }

    /// Saved Rename v2 Source only; the initial reference-only route is unchanged.
    pub(super) fn new_saved_rename_source(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if !rename_source_field(field) {
            return None;
        }
        let kind = LiteralKind::FilePath;
        let value = kind.seed(prior);
        let name = field.key;
        Some(Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, &value, name, name, cx)),
        })
    }

    /// The exact literal-only input of Extract JSON v1.
    pub(super) fn new_extract_json(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [value, _, _] = crate::catalog::extract_json_v1_fields()?;
        if !std::ptr::eq(value, field) {
            return None;
        }
        let name = field.key;
        Some(Self {
            kind: LiteralKind::ExtractJson,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        })
    }

    pub(super) fn new_request_input_literal(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [schema, timeout, _] = crate::catalog::request_input_v2_fields()?;
        let name = field.key;
        if std::ptr::eq(field, schema) {
            let kind = LiteralKind::RequestInputSchema;
            return Some(Self {
                kind,
                preserve_empty: false,
                input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
            });
        }
        std::ptr::eq(field, timeout).then(|| {
            let kind = LiteralKind::RequestInputTimeout(wait_duration_units::Unit::Milliseconds);
            Self {
                kind,
                preserve_empty: false,
                input: cx.new(|cx| TextInput::single_line(theme, "", name, cx)),
            }
        })
    }

    /// Explicit Confirm v2 Insert-only opt-in; other Duration fields remain unsupported.
    pub(super) fn new_confirm_timeout(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Self {
        let name = field.key;
        Self {
            kind: LiteralKind::ConfirmTimeout(wait_duration_units::Unit::Milliseconds),
            preserve_empty: false,
            input: cx.new(|cx| TextInput::single_line(theme, "", name, cx)),
        }
    }

    /// A basename is a single literal, never a path chooser or a reference.
    pub(super) fn new_rename_basename(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Self {
        let name = field.key;
        Self {
            kind: LiteralKind::Text {
                required: true,
                split_separator: false,
            },
            preserve_empty: false,
            input: cx.new(|cx| TextInput::single_line(theme, "", name, cx)),
        }
    }

    pub(super) fn new_pdf_pages(field: &Field, theme: Theme, cx: &mut Context<Studio>) -> Self {
        let name = field.key;
        Self {
            kind: LiteralKind::PdfPages,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        }
    }

    pub(super) fn new_pdf_path(field: &Field, theme: Theme, cx: &mut Context<Studio>) -> Self {
        let name = field.key;
        Self {
            kind: if field.ty == FieldType::FolderPath {
                LiteralKind::PdfFolder
            } else {
                LiteralKind::BoundedFilePath
            },
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        }
    }

    pub(super) fn new_file_unzip_operand(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [source, folder, _, _] = crate::catalog::file_unzip_authoring_fields()?;
        let kind = if std::ptr::eq(field, source) {
            LiteralKind::FilePath
        } else if std::ptr::eq(field, folder) {
            LiteralKind::InertFolder
        } else {
            return None;
        };
        let name = field.key;
        Some(Self {
            kind,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        })
    }

    pub(super) fn new_inert_folder_source(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let list = crate::catalog::file_list_authoring_fields()
            .is_some_and(|[folder, ..]| std::ptr::eq(field, folder));
        let mkdir = crate::catalog::file_mkdir_authoring_fields()
            .is_some_and(|[folder, _]| std::ptr::eq(field, folder));
        if !(list || mkdir) {
            return None;
        }
        let name = field.key;
        Some(Self {
            kind: LiteralKind::InertFolder,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        })
    }

    /// Seed the existing inert FolderPath buffer from an exact saved File
    /// List Folder operand. References never become literal path strings.
    pub(super) fn new_saved_list_folder_source(
        field: &Field,
        prior: Option<&Input>,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let [folder, ..] = crate::catalog::file_list_authoring_fields()?;
        if !std::ptr::eq(folder, field) {
            return None;
        }
        let name = field.key;
        let seed = match prior {
            Some(Input::FolderPath(raw)) => raw.as_str(),
            Some(Input::Variable(_)) | None => "",
            _ => return None,
        };
        Some(Self {
            kind: LiteralKind::InertFolder,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, seed, name, name, cx)),
        })
    }

    pub(super) fn new_file_collection_paths(
        field: &Field,
        merge: bool,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Self {
        let name = field.key;
        Self {
            kind: LiteralKind::FileCollectionPaths { merge },
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        }
    }

    pub(super) fn new_file_collection_destination(
        field: &Field,
        theme: Theme,
        cx: &mut Context<Studio>,
    ) -> Self {
        let name = field.key;
        Self {
            kind: LiteralKind::BoundedFilePath,
            preserve_empty: false,
            input: cx.new(|cx| TextInput::multiline(theme, "", name, name, cx)),
        }
    }

    /// Plain text and whole numbers. Every other literal has a control, a unit
    /// or a notation of its own beside it.
    pub(super) fn fits_a_row(&self) -> bool {
        matches!(
            self.kind,
            LiteralKind::Text { .. }
                | LiteralKind::Boolean
                | LiteralKind::Integer
                | LiteralKind::DateAddAmount
        )
    }

    pub(super) fn entity(&self) -> &Entity<TextInput> {
        &self.input
    }

    pub(super) fn parse(&self, cx: &App) -> Result<Option<Input>, Msg> {
        parse_staged_literal(self.kind, self.input.read(cx).value(), self.preserve_empty)
    }
}

pub(super) fn month_boundary_input(choice: Option<MonthBoundary>) -> Result<Input, Msg> {
    choice
        .map(|boundary| Input::Text(boundary.wire().into()))
        .ok_or(Msg::Source(
            "Choose start or end of month",
            "Chọn đầu hoặc cuối tháng",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_catalog::Choices;

    #[test]
    fn browser_wait_timeout_keeps_optional_stable_ms_omittable_and_bounded() {
        let optional = LiteralKind::BrowserTimeout { required: false };
        assert_eq!(optional.parse(""), Ok(None));
        assert!(optional.parse("0").is_err());
        assert!(optional.parse("60001").is_err());
        assert!(optional.parse("60000").is_ok());
        assert!(matches!(
            LiteralKind::BrowserTimeout { required: true }.parse("1000"),
            Ok(Some(Input::Duration(_)))
        ));
    }

    fn kind(key: &'static str, ty: FieldType, required: bool) -> LiteralKind {
        LiteralKind::for_field(&Field {
            key,
            role: FieldRole::Input,
            ty,
            required,
            choices: Choices::Unspecified,
        })
        .expect("supported native literal")
    }

    #[test]
    fn zip_file_array_keeps_opaque_bytes_and_rejects_non_string_or_duplicate_values() {
        let raw = r#"[" b ","a\n\u0065\u0301","é"]"#;
        assert_eq!(
            file_paths_from_json(raw, 1, ZIP_FILE_LIST_REQUIRED).ok(),
            FilePathList::new(vec![" b ".into(), "a\ne\u{301}".into(), "é".into()])
        );
        for bad in [
            "",
            "[]",
            "[null]",
            "[3]",
            r#"["x","x"]"#,
            r#"[" "]"#,
            r#"[{"type":"FilePath","value":"x"}]"#,
        ] {
            assert!(
                file_paths_from_json(bad, 1, ZIP_FILE_LIST_REQUIRED).is_err(),
                "{bad:?}"
            );
        }
        let over = format!(r#"["x"]{}"#, " ".repeat(65_536));
        assert!(file_paths_from_json(&over, 1, ZIP_FILE_LIST_REQUIRED).is_err());
    }

    #[test]
    fn pdf_extract_page_lines_keep_order_and_reject_ambiguous_notation() {
        assert_eq!(
            pdf_page_lines("7\n2\n1000000").ok(),
            PdfPageList::new(vec![7, 2, 1_000_000])
        );
        assert_eq!(
            pdf_page_lines("7, 2–4\n6").ok(),
            PdfPageList::new(vec![7, 2, 3, 4, 6])
        );
        let limit = (1..=256)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(pdf_page_lines(&limit).is_ok());
        for bad in [
            "", "2\n", "0", "-2", "+2", "02", "٢", "2 ", "1,,2", "2-1", "1000001", "2\n2", "1-257",
            "2, 2–4",
        ] {
            assert!(pdf_page_lines(bad).is_err(), "{bad:?}");
        }
        assert!(pdf_page_lines(&format!("{limit}\n257")).is_err());
    }

    #[test]
    fn literal_text_retains_exact_values_and_existing_empty_rules() {
        let text = kind("text", FieldType::Text, true);
        let raw = " 0017 \n";
        assert_eq!(text.seed(Some(&Input::Text(raw.into()))), raw);
        assert_eq!(text.parse(raw).ok(), Some(Some(Input::Text(raw.into()))));
        let replace = kind("to", FieldType::Text, true);
        assert_eq!(replace.parse("").ok(), Some(Some(Input::Text("".into()))));
        let split = kind("delimiter", FieldType::Text, true);
        assert!(matches!(split.parse(""), Err(Msg::SplitDelimiterRequired)));
        assert_eq!(split.parse(" ").ok(), Some(Some(Input::Text(" ".into()))));
        assert_eq!(
            kind("delimiter", FieldType::Text, false).parse("").ok(),
            Some(None)
        );
        let path = kind("path", FieldType::FilePath, true);
        assert!(matches!(path.parse("  "), Err(Msg::PathRequired)));
        assert_eq!(
            path.parse(" a ").ok(),
            Some(Some(Input::FilePath(" a ".into())))
        );
    }

    #[test]
    fn file_read_text_encoding_preserves_only_the_existing_explicit_empty_literal() {
        use lensweft_catalog::{Kind, resolve};

        let encoding = |id| {
            let Kind::Action(action) = &resolve(id, Some(1)).unwrap().kind else {
                panic!("expected a canonical action");
            };
            action
                .fields
                .iter()
                .find(|field| field.key == "encoding")
                .unwrap()
        };
        let field = encoding("file.read_text");
        let kind = LiteralKind::for_field(field).unwrap();
        let empty = Input::Text(String::new());
        let nonempty = Input::Text("utf-8".into());
        for (prior, expected) in [
            (None, None),
            (Some(&empty), Some(empty.clone())),
            (Some(&nonempty), None),
        ] {
            let keep = preserve_imported_empty_encoding(field, prior);
            assert_eq!(parse_staged_literal(kind, "", keep).unwrap(), expected);
            assert_eq!(
                parse_staged_literal(kind, " raw ", keep).unwrap(),
                Some(Input::Text(" raw ".into()))
            );
        }
        let same_shape = Field {
            key: "encoding",
            role: FieldRole::Input,
            ty: FieldType::Text,
            required: false,
            choices: Choices::Unspecified,
        };
        assert!(!preserve_imported_empty_encoding(&same_shape, Some(&empty)));
        assert!(!preserve_imported_empty_encoding(
            encoding("csv.read"),
            Some(&empty)
        ));
    }

    #[test]
    fn archive_pdf_path_bounds_share_editor_rule_without_capping_ordinary_filepath() {
        let resume = format!(" {} ", "é".repeat(511));
        let over = format!("{resume}x");
        assert_eq!(resume.len(), 1024);
        assert_eq!(over.len(), 1025);
        assert!(FilePathList::new(vec![resume.clone()]).is_some());
        assert!(FilePathList::new(vec![over.clone()]).is_none());
        assert_eq!(
            LiteralKind::BoundedFilePath.parse(&resume).ok(),
            Some(Some(Input::FilePath(resume.clone())))
        );
        assert_eq!(
            LiteralKind::PdfFolder.parse(&resume).ok(),
            Some(Some(Input::FolderPath(resume)))
        );
        assert!(matches!(
            LiteralKind::BoundedFilePath.parse("  "),
            Err(Msg::PathRequired)
        ));
        for raw in ["", "  \t", over.as_str()] {
            assert!(LiteralKind::BoundedFilePath.parse(raw).is_err());
            assert!(LiteralKind::PdfFolder.parse(raw).is_err());
        }
        assert_eq!(
            kind("path", FieldType::FilePath, true).parse(&over).ok(),
            Some(Some(Input::FilePath(over)))
        );
    }

    #[test]
    fn literal_date_and_month_choice_are_exact_and_independent() {
        let date = kind("value", FieldType::Date, true);
        for valid in ["0001-01-01", "2024-02-29", "2400-02-29", "9999-12-31"] {
            let value = Date::from_wire(valid).unwrap();
            assert_eq!(date.parse(valid).ok(), Some(Some(Input::Date(value))));
            assert_eq!(date.seed(Some(&Input::Date(value))), valid);
        }
        assert_eq!(date.seed(Some(&Input::Text("2024-02-29".into()))), "");
        for invalid in [
            "",
            "2024-2-29",
            " 2024-02-29 ",
            "2100-02-29",
            "2024-02-29T00:00:00Z",
        ] {
            assert!(
                matches!(date.parse(invalid), Err(Msg::Source(..))),
                "{invalid:?}"
            );
        }
        assert!(matches!(month_boundary_input(None), Err(Msg::Source(..))));
        assert_eq!(
            month_boundary_input(Some(MonthBoundary::Start)).ok(),
            Some(Input::Text("start_of_month".into()))
        );
        assert_eq!(
            month_boundary_input(Some(MonthBoundary::End)).ok(),
            Some(Input::Text("end_of_month".into()))
        );
    }

    #[test]
    fn unsupported_directed_fields_do_not_get_fallback_literal_editors() {
        for ty in [
            FieldType::Boolean,
            FieldType::Integer,
            FieldType::Decimal,
            FieldType::JSON,
            FieldType::DataTable,
            FieldType::Record,
        ] {
            assert_eq!(
                LiteralKind::for_field(&Field {
                    key: "value",
                    role: FieldRole::Input,
                    ty,
                    required: true,
                    choices: Choices::Unspecified,
                }),
                None
            );
        }
        for (role, choices) in [
            (FieldRole::Output, Choices::Unspecified),
            (FieldRole::VariableInput, Choices::Unspecified),
            (
                FieldRole::Input,
                Choices::Known(&["start_of_month", "end_of_month"]),
            ),
            (FieldRole::Input, Choices::Unconfirmed),
        ] {
            assert_eq!(
                LiteralKind::for_field(&Field {
                    key: "value",
                    role,
                    ty: FieldType::Text,
                    required: true,
                    choices,
                }),
                None
            );
        }
    }
}

#[test]
fn confirm_timeout_in_minutes_names_the_limit() {
    let Err(problem) =
        LiteralKind::ConfirmTimeout(wait_duration_units::Unit::Minutes).parse("2000")
    else {
        panic!()
    };
    for (locale, limit) in [(Locale::En, "1,440 minutes"), (Locale::Vi, "1.440 phút")] {
        assert!(
            locale.label(problem).contains(limit),
            "{}",
            locale.label(problem)
        );
    }
}
