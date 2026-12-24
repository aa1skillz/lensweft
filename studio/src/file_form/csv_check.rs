//! A form-local sample of the file the user explicitly chose to inspect.
use super::*;
use lensweft_runtime::{
    ReadError,
    csv::{CsvPreview, Delimiter, EncodingReason, check_selected},
    file_encoding::FileEncoding,
};
use lensweft_wait::{Deadline, StopSignal};
use std::{path::Path, sync::Arc, time::Duration};

const CHECK_FILE: Msg = Msg::Source("Check file", "Kiểm tra tệp");

pub(super) struct Visit {
    row: usize,
    focus: FocusHandle,
    request: Option<Request>,
    /// The person has set the delimiter or the encoding in this form, also to
    /// the default. A check proposes nothing for it any more.
    chosen: [bool; 2],
    _watch: gpui::Subscription,
}

struct Request {
    path: String,
    token: Rc<()>,
    pin: DraftPin,
    stop: StopSignal,
    /// Whether the step had no delimiter and no encoding at the check.
    open: [bool; 2],
    result: Option<Result<CsvPreview, ReadError>>,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl Visit {
    pub(super) fn new(entry: &Entry, rows: &[Row], cx: &mut Context<Studio>) -> Option<Self> {
        let row = rows
            .iter()
            .position(|row| saved_csv_read_path_field(entry, row.field))?;
        let input = rows[row].input.as_ref()?.entity();
        let watch = cx.observe(input, |studio, changed, cx| {
            let Some(visit) = studio
                .open_binding_form()
                .and_then(|form| form.csv_check.as_mut())
            else {
                return;
            };
            if visit
                .request
                .as_ref()
                .is_some_and(|request| changed.read(cx).value() != request.path)
            {
                visit.request = None;
            }
            cx.notify();
        });
        Some(Self {
            row,
            focus: cx.focus_handle().tab_stop(true),
            request: None,
            chosen: [false; 2],
            _watch: watch,
        })
    }

    pub(super) fn focus(&self, row: usize, item: &Row, cx: &App) -> Option<&FocusHandle> {
        (row == self.row && Path::new(item.literal()?.read(cx).value()).is_absolute())
            .then_some(&self.focus)
    }

    fn current_request<'a>(&'a self, rows: &[Row], cx: &App) -> Option<&'a Request> {
        let request = self.request.as_ref()?;
        let text = rows.get(self.row)?.literal()?.read(cx);
        (!text.is_composing() && text.value() == request.path).then_some(request)
    }

    /// The path that the user asked to check, while the form still has it.
    pub(super) fn checked_file(&self, rows: &[Row], cx: &App) -> Option<String> {
        Some(self.current_request(rows, cx)?.path.clone())
    }

    pub(super) fn override_choice(&mut self, option: CsvReadOption) {
        self.chosen[option_index(option)] = true;
    }

    fn suggestion(&self, rows: &[Row], option: CsvReadOption, cx: &App) -> Option<&'static str> {
        let request = self.current_request(rows, cx)?;
        let sample = request.result.as_ref()?.as_ref().ok()?;
        if self.chosen[option_index(option)]
            || !request.open[option_index(option)]
            || rows
                .iter()
                .any(|row| CsvReadOption::exact(row.field) == Some(option) && row.index != 0)
        {
            return None;
        }
        match option {
            CsvReadOption::Encoding if !sample.columns.is_empty() => Some(sample.encoding.id()),
            CsvReadOption::Delimiter => sample.delimiter.map(Delimiter::id),
            _ => None,
        }
    }

    pub(super) fn shown_choice(
        &self,
        rows: &[Row],
        choice: CsvReadOption,
        cx: &App,
    ) -> Option<usize> {
        let id = self.suggestion(rows, choice, cx)?;
        choice
            .ids()
            .iter()
            .position(|&value| value == id)
            .map(|i| i + 1)
    }

    pub(super) fn apply(
        &self,
        rows: &[Row],
        bindings: &mut Bindings,
        draft: &Draft,
        session: &Rc<()>,
        cx: &App,
    ) -> bool {
        let Some(request) = self.current_request(rows, cx) else {
            return false;
        };
        if !request.pin.matches_draft(session, draft) {
            return false;
        }
        let mut changed = false;
        for (option, default) in [
            (CsvReadOption::Delimiter, Delimiter::Comma.id()),
            (CsvReadOption::Encoding, FileEncoding::Utf8.id()),
        ] {
            let key = option.field_identity().key;
            let Some(id) = self.suggestion(rows, option, cx) else {
                continue;
            };
            if bindings.inputs.contains_key(key) || default == id {
                continue;
            }
            bindings.inputs.insert(key.into(), Input::Text(id.into()));
            changed = true;
        }
        changed
    }
}

fn option_index(option: CsvReadOption) -> usize {
    match option {
        CsvReadOption::Delimiter => 0,
        CsvReadOption::Encoding => 1,
    }
}

impl Studio {
    pub(super) fn start_csv_check(
        &mut self,
        row: usize,
        expected: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || expected.is_some_and(|focus| !focus.is_rendered(window)) {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let saved: Vec<&'static str> = match self.document.editable().and_then(Draft::selected_node)
        {
            Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) => [CsvReadOption::Delimiter, CsvReadOption::Encoding]
                .map(|option| option.field_identity().key)
                .into_iter()
                .filter(|key| node.bindings().inputs.contains_key(*key))
                .collect(),
            _ => Vec::new(),
        };
        let Some(form) = self.open_binding_form() else {
            return;
        };
        let Some(item) = form.rows.get(row) else {
            return;
        };
        let Some(visit) = &mut form.csv_check else {
            return;
        };
        let Some(focus) = visit.focus(row, item, cx) else {
            return;
        };
        if expected.is_some_and(|expected| focus != expected)
            || item
                .literal()
                .is_none_or(|input| input.read(cx).is_composing())
        {
            return;
        }
        let Some(path) = item
            .literal()
            .map(|input| input.read(cx).value().to_owned())
        else {
            return;
        };
        let token = Rc::new(());
        let stop = StopSignal::default();
        let control = Arc::new(stop.control());
        let Ok(deadline) = Deadline::after(Duration::from_secs(5)) else {
            return;
        };
        // A form for the path alone has no rows for them: ask the saved step.
        let open = [CsvReadOption::Delimiter, CsvReadOption::Encoding].map(|option| {
            let mut rows = form.rows.iter();
            match rows.find(|row| CsvReadOption::exact(row.field) == Some(option)) {
                Some(row) => row.index == 0,
                None => !saved.contains(&option.field_identity().key),
            }
        });
        visit.request = Some(Request {
            path: path.clone(),
            token: token.clone(),
            pin: pin.clone(),
            stop,
            open,
            result: None,
        });
        let task = cx.background_spawn(async move { check_selected(path, control, deadline) });
        cx.spawn_in(window, async move |studio, cx| {
            let result = task.await;
            let _ = studio.update_in(cx, |studio, _, cx| {
                if !pin.matches(studio) {
                    return;
                }
                let Some(form) = studio.open_binding_form() else {
                    return;
                };
                let Some(visit) = &mut form.csv_check else {
                    return;
                };
                if !visit
                    .current_request(&form.rows, cx)
                    .is_some_and(|request| Rc::ptr_eq(&request.token, &token))
                {
                    return;
                }
                if let Some(request) = &mut visit.request {
                    request.result = Some(result);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn csv_check_button(
        &self,
        form: &BindingForm,
        row: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let focus = form
            .csv_check
            .as_ref()?
            .focus(row, form.rows.get(row)?, cx)?;
        let click = focus.clone();
        let keyboard = focus.clone();
        Some(
            div()
                .relative()
                .flex_none()
                .children(form.exact_control_reveal(focus))
                .child(
                    button(theme, focus)
                        .debug_selector(|| "csv-check-file".into())
                        .track_focus(focus)
                        .key_context("ActivateChoice")
                        .px_2()
                        .child(self.locale.label(CHECK_FILE))
                        .on_click(cx.listener(move |studio, _, w, cx| {
                            studio.start_csv_check(row, Some(&click), w, cx)
                        }))
                        .on_action(cx.listener(move |studio, _: &ActivateChoice, w, cx| {
                            studio.start_csv_check(row, Some(&keyboard), w, cx)
                        })),
                )
                .into_any_element(),
        )
    }

    pub(super) fn csv_check_preview(
        &self,
        form: &BindingForm,
        row: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let visit = form.csv_check.as_ref().filter(|visit| visit.row == row)?;
        let request = visit.current_request(&form.rows, cx)?;
        if !request.pin.matches(self) {
            return None;
        }
        let locale = self.locale;
        let note = |text: String| {
            div()
                .id("csv-check-state")
                .debug_selector(|| "csv-check-state".into())
                .role(Role::Status)
                .aria_label(text.clone())
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let sample = match &request.result {
            None => {
                return Some(
                    note(
                        locale
                            .label(Msg::Source("Checking file…", "Đang kiểm tra tệp…"))
                            .into(),
                    )
                    .into_any_element(),
                );
            }
            Some(Err(error)) => {
                return Some(note(run_results::file_message(*error, locale)).into_any_element());
            }
            Some(Ok(sample)) => sample,
        };
        let encoding = CsvReadOption::Encoding
            .caption(Some(&Input::Text(sample.encoding.id().into())), locale);
        let reason = locale.label(match sample.encoding_reason {
            EncodingReason::ByteOrderMark => Msg::Source(
                "The file starts with a Unicode mark.",
                "Tệp bắt đầu bằng dấu Unicode.",
            ),
            EncodingReason::ValidUtf8 => {
                Msg::Source("The sample is valid UTF-8.", "Mẫu là UTF-8 hợp lệ.")
            }
            EncodingReason::VietnameseMarks => Msg::Source(
                "The sample looks like Vietnamese in a Windows encoding. Check the letters below.",
                "Mẫu có vẻ là tiếng Việt theo bảng mã Windows. Hãy kiểm tra chữ bên dưới.",
            ),
            EncodingReason::WindowsEncoding => Msg::Source(
                "The sample fits a Windows encoding. Check the letters below.",
                "Mẫu phù hợp với một bảng mã Windows. Hãy kiểm tra chữ bên dưới.",
            ),
        });
        let delimiter = match sample.delimiter {
            Some(delimiter) => {
                let name = CsvReadOption::Delimiter
                    .caption(Some(&Input::Text(delimiter.id().into())), locale);
                let columns = locale.quantity(sample.column_count);
                let rows = locale.quantity(sample.matched_rows);
                match locale {
                    Locale::En => format!(
                        "{name} separates {columns} columns in the header and {rows} sample rows."
                    ),
                    Locale::Vi => {
                        format!("{name} phân tách {columns} cột trong tiêu đề và {rows} dòng mẫu.")
                    }
                }
            }
            None => locale
                .label(Msg::Source(
                    "No clear separator. Check the Delimiter setting.",
                    "Chưa xác định được dấu phân cách. Hãy kiểm tra mục Dấu phân cách.",
                ))
                .to_owned(),
        };
        let message = format!("{encoding}. {reason} {delimiter}");
        let cells = |row: usize, cells: &[String]| {
            div()
                .id(("csv-check-row", row))
                .role(Role::Row)
                .flex()
                .gap_1()
                .min_w_0()
                .children(cells.iter().enumerate().map(|(column, cell)| {
                    let text = run_results::readable(cell);
                    div()
                        .id(("csv-check-cell", row * 16 + column))
                        .role(if row == 0 {
                            Role::ColumnHeader
                        } else {
                            Role::Cell
                        })
                        .aria_label(text.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .px_1()
                        .child(text)
                }))
        };
        let title = locale.label(Msg::Source("First rows", "Các dòng đầu"));
        let on_apply = [CsvReadOption::Delimiter, CsvReadOption::Encoding]
            .into_iter()
            .any(|option| visit.suggestion(&form.rows, option, cx).is_some());
        Some(
            div()
                .id("csv-check-preview")
                .debug_selector(|| "csv-check-preview".into())
                .role(Role::Group)
                .flex()
                .flex_col()
                .min_w_0()
                .gap_1()
                .p_2()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .child(note(message))
                .when(on_apply, |panel| {
                    panel.child(div().text_size(px(metrics::CAPTION)).child(locale.label(
                        Msg::Source(
                            "Apply uses the suggested settings unless you change them.",
                            "Áp dụng dùng các tùy chọn đề xuất nếu bạn chưa đổi.",
                        ),
                    )))
                })
                .when(!sample.columns.is_empty(), |panel| {
                    panel
                        .child(div().text_size(px(metrics::CAPTION)).child(title))
                        .child(
                            cells(0, &sample.columns)
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme.selection)),
                        )
                        .children(
                            sample
                                .rows
                                .iter()
                                .enumerate()
                                .map(|(i, row)| cells(i + 1, row)),
                        )
                })
                .into_any_element(),
        )
    }
}
