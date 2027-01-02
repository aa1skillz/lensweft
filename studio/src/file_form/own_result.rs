//! The value that a new step makes for its own result. It has a ready name,
//! and one line says so; a value that is there already is the exception.
use super::*;

const TITLE: Msg = Msg::Source("Save as", "Lưu với tên");

/// What the result of an action is called when nobody says otherwise.
pub(super) fn ready_name(entry: &Entry, field: &Field) -> Msg {
    let (en, vi) = match (entry.id, field.key) {
        ("boolean.and", _) => ("both true", "cả hai đều đúng"),
        ("boolean.not", _) => ("opposite", "giá trị ngược lại"),
        ("boolean.or", _) => ("either true", "một trong hai đúng"),
        ("browser.extract_table", _) => ("web table", "bảng trên trang"),
        ("browser.get_text", _) => ("web text", "chữ trên trang"),
        ("browser.launch", _) => ("browser", "trình duyệt"),
        ("clipboard.read", _) => ("copied text", "chữ đã sao chép"),
        ("csv.write", _) => ("saved file", "tệp đã lưu"),
        ("data.extract_json", _) => ("JSON part", "phần JSON"),
        ("data.lookup", _) => ("found row", "dòng tìm thấy"),
        ("data.map_columns", _) => ("changed table", "bảng đã đổi cột"),
        ("data.parse_json", _) => ("JSON data", "dữ liệu JSON"),
        ("date.add", _) => ("new date", "ngày mới"),
        ("date.boundary", _) => ("month edge", "ngày đầu hoặc cuối tháng"),
        ("date.compare", _) => ("date check", "kết quả so ngày"),
        ("date.components", "year") => ("year", "năm"),
        ("date.components", "month") => ("month", "tháng"),
        ("date.components", _) => ("day", "ngày trong tháng"),
        ("date.difference", _) => ("days between", "số ngày cách nhau"),
        ("date.format", _) => ("date text", "ngày dạng chữ"),
        ("date.now", _) => ("today", "hôm nay"),
        ("date.parse", _) => ("date", "ngày"),
        ("date.weekday", _) => ("weekday", "thứ trong tuần"),
        ("excel.create" | "excel.open", _) => ("workbook", "sổ Excel"),
        ("excel.create_file", _) => ("Excel file", "tệp Excel"),
        ("excel.list_sheets", _) => ("sheet names", "tên các trang tính"),
        ("excel.read_file" | "excel.read_range", _) => ("Excel table", "bảng Excel"),
        ("file.checksum", _) => ("checksum", "mã kiểm tra"),
        ("file.copy", _) => ("copied file", "tệp đã sao chép"),
        ("file.exists", _) => ("file exists", "tệp có tồn tại"),
        ("file.info", _) => ("file details", "thông tin tệp"),
        ("file.list", _) => ("files", "danh sách tệp"),
        ("file.mkdir", _) => ("new folder", "thư mục mới"),
        ("file.move", _) => ("moved file", "tệp đã chuyển"),
        ("file.read_text", _) => ("file text", "nội dung tệp"),
        ("file.rename", _) => ("renamed file", "tệp đã đổi tên"),
        ("file.unzip", _) => ("unpacked files", "các tệp đã giải nén"),
        ("file.write_text", _) => ("text file", "tệp văn bản"),
        ("file.zip", _) => ("zip file", "tệp nén"),
        ("http.request", "table") => ("web rows", "các dòng từ web"),
        ("http.request", _) => ("web answer", "phản hồi từ web"),
        ("list.contains", _) => ("is in list", "có trong danh sách"),
        ("list.get", _) => ("list item", "mục trong danh sách"),
        ("list.length", _) => ("number of items", "số mục"),
        ("list.reverse", _) => ("reversed list", "danh sách đảo ngược"),
        ("list.slice", _) => ("part of list", "một phần danh sách"),
        ("number.abs", _) => ("absolute value", "giá trị tuyệt đối"),
        ("number.add", _) => ("sum", "tổng"),
        ("number.clamp", _) => ("limited number", "số đã giới hạn"),
        ("number.compare", _) => ("number check", "kết quả so số"),
        ("number.divide", _) => ("quotient", "thương"),
        ("number.max", _) => ("larger number", "số lớn hơn"),
        ("number.min", _) => ("smaller number", "số nhỏ hơn"),
        ("number.multiply", _) => ("product", "tích"),
        ("number.negate", _) => ("opposite number", "số đối"),
        ("number.remainder", _) => ("remainder", "số dư"),
        ("number.subtract", _) => ("difference", "hiệu"),
        ("pdf.extract_pages", _) => ("PDF pages", "các trang PDF"),
        ("pdf.merge", _) => ("merged PDF", "PDF đã ghép"),
        ("pdf.split", _) => ("PDF parts", "các phần PDF"),
        ("system.choose_file", _) => ("chosen file", "tệp đã chọn"),
        ("system.choose_folder", _) => ("chosen folder", "thư mục đã chọn"),
        ("system.confirm", _) => ("confirmed", "đã xác nhận"),
        ("system.environment", _) => ("environment value", "giá trị môi trường"),
        ("system.request_input", _) => ("answers", "các câu trả lời"),
        ("system.session", _) => ("Windows session", "phiên Windows"),
        ("text.case", _) => ("changed text", "chữ đã đổi kiểu"),
        ("text.compare", _) => ("text check", "kết quả so chữ"),
        ("text.count", _) => ("number of matches", "số lần xuất hiện"),
        ("text.index_of", _) => ("position", "vị trí"),
        ("text.join", _) => ("joined text", "chữ đã nối"),
        ("text.length", _) => ("text length", "độ dài chữ"),
        ("text.pad", _) => ("padded text", "chữ đã thêm cho đủ dài"),
        ("text.regex", _) => ("matches", "các đoạn khớp"),
        ("text.repeat", _) => ("repeated text", "chữ đã lặp lại"),
        ("text.replace", _) => ("replaced text", "chữ đã thay"),
        ("text.sanitize_filename", _) => ("safe file name", "tên tệp hợp lệ"),
        ("text.split", _) => ("parts", "các phần"),
        ("text.substring", _) => ("part of text", "một phần chữ"),
        ("text.trim", _) => ("trimmed text", "chữ đã bỏ khoảng trắng"),
        ("text.format", _) => ("text", "văn bản"),
        ("word.open", _) => ("document", "tài liệu"),
        _ => ("result", "kết quả"),
    };
    Msg::Source(en, vi)
}

/// The type of the value that takes this result. Set variable takes any type:
/// a typed value is a text there until a chosen one says otherwise.
pub(super) fn value_type(entry: &Entry, field: &Field) -> Option<Scalar> {
    if field.role != FieldRole::Output {
        return None;
    }
    lensweft_editor::result_type(entry.id, entry.version, field.key)
        .or_else(|| (field.ty == FieldType::Any).then_some(Scalar::Text))
}

impl NewLocal {
    /// `others` are the new values of the rows before this one.
    pub(super) fn ready(
        entry: &Entry,
        field: &Field,
        draft: &Draft,
        others: &mut Vec<Variable>,
        ui: (Theme, Locale),
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let ty = value_type(entry, field)?;
        let (theme, locale) = ui;
        let taken: Vec<_> = others.iter().map(|other| other.name.clone()).collect();
        let name = draft.free_name(locale.label(ready_name(entry, field)), &taken);
        let declaration = Variable {
            name: name.clone(),
            ..draft.new_value(ty, others.len())
        };
        others.push(declaration.clone());
        let input = cx.new(|cx| {
            let hint = locale.label(Msg::Source("Name of the new value", "Tên giá trị mới"));
            TextInput::single_line(theme, "", hint, cx)
                .result_name(match field.ty {
                    FieldType::Boolean => crate::style::Family::Logic,
                    FieldType::Integer | FieldType::Decimal => crate::style::Family::Number,
                    FieldType::List
                    | FieldType::Record
                    | FieldType::DataTable
                    | FieldType::Date
                    | FieldType::DateTime => crate::style::Family::Table,
                    FieldType::FilePath | FieldType::FolderPath => crate::style::Family::File,
                    _ => crate::style::Family::Text,
                })
                .with_offered_value(&name)
                .with_accessible_name(locale.label(TITLE).into())
        });
        Some(Self {
            declaration,
            name: input,
            direct_focus: Some(cx.focus_handle()),
            previous_existing: None,
        })
    }

    pub(super) fn value(&self, cx: &App) -> Variable {
        Variable {
            name: self.name.read(cx).value().trim().to_owned(),
            ..self.declaration.clone()
        }
    }
}

impl BindingForm {
    /// The values that this new step makes, once each has a name of its own.
    /// The keyboard goes to the first name that cannot be used.
    pub(super) fn new_values(
        &self,
        draft: &Draft,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<Vec<Variable>, &'static str> {
        if self.editing() {
            return Ok(Vec::new());
        }
        let mut new: Vec<Variable> = Vec::new();
        for local in self.rows.iter().filter_map(Row::active_local) {
            let mut value = local.value(cx);
            if let Some(ty) = self.type_that_goes_in(draft, locale, cx) {
                value.ty = ty;
            }
            let taken: Vec<_> = new.iter().map(|other| other.name.clone()).collect();
            let name = &value.name;
            if name.is_empty()
                || name.chars().any(char::is_control)
                || draft.free_name(name, &taken) != *name
            {
                window.focus(&local.name.focus_handle(cx), cx);
                self.reveal_focus(window, cx);
                return Err(locale.label(if name.is_empty() {
                    Msg::Source("Give the result a name.", "Hãy đặt tên cho kết quả.")
                } else {
                    Msg::Source(
                        "Another value has this name. Choose a different one.",
                        "Đã có giá trị khác mang tên này. Hãy chọn tên khác.",
                    )
                }));
            }
            new.push(value);
        }
        Ok(new)
    }

    /// Set variable keeps the type of the value that is chosen for it.
    fn type_that_goes_in(&self, draft: &Draft, locale: Locale, cx: &App) -> Option<Scalar> {
        if self.entry.id != crate::catalog::SET_VARIABLE_ID {
            return None;
        }
        let input = self
            .rows
            .iter()
            .find(|row| row.field.role == FieldRole::Input)?;
        let Ok(Change::Input {
            value: Some(Input::Variable(chosen)),
            ..
        }) = input.change(locale, cx)
        else {
            return None;
        };
        let known = draft.document().variables().iter();
        known.into_iter().find(|v| v.id == chosen).map(|v| v.ty)
    }

    /// Whether the line of this row can change between a new value and one
    /// that is there.
    pub(super) fn result_can_change(&self, index: usize) -> bool {
        let row = self.rows.get(index);
        !self.editing()
            && row.is_some_and(|row| {
                let own = row.new_local.as_ref();
                row.field.role == FieldRole::Output
                    && !row.choices.is_empty()
                    && own.is_some_and(|own| own.direct_focus.is_some())
            })
    }
}

impl Studio {
    /// The result of a new step: its name, and a quiet way to a value that is
    /// there already.
    pub(super) fn own_result(
        &self,
        index: usize,
        form: &BindingForm,
        name: &str,
        ui: (Theme, Locale),
        cx: &Context<Self>,
    ) -> Option<Div> {
        let row = form.rows.get(index)?;
        if row.field.role != FieldRole::Output {
            return None;
        }
        use crate::style::{Family, Icon};
        let (family, icon) = match form.rows[index].field.ty {
            FieldType::Boolean => (Family::Logic, Icon::Toggle),
            FieldType::Integer | FieldType::Decimal => (Family::Number, Icon::Calculator),
            FieldType::Date | FieldType::DateTime => (Family::Table, Icon::Calendar),
            FieldType::List => (Family::Table, Icon::List),
            FieldType::Record => (Family::Table, Icon::Json),
            FieldType::DataTable => (Family::Table, Icon::Table),
            FieldType::FilePath | FieldType::FolderPath => (Family::File, Icon::File),
            _ => (Family::Text, Icon::FormatText),
        };
        let tone = ui.0.tone(family);
        let Some(own) = row.active_local() else {
            if !one_field::lists()
                || !form.result_can_change(index)
                || form
                    .rows
                    .iter()
                    .filter(|r| r.field.role == FieldRole::Output)
                    .count()
                    != 1
            {
                return None;
            }
            let (theme, locale) = ui;
            let offered = self.offered(form, index, locale);
            let (_, value) = offered.iter().find(|(pick, _)| *pick == row.picked())?;
            let title = locale.label(TITLE);
            let trigger = button(theme, &row.focus)
                .debug_selector(move || format!("r4-config-choice-{index}"))
                .track_focus(&row.focus)
                .aria_label(format!("{title} {value}"))
                .h(px(28.))
                .max_w(px(190.))
                .px_2()
                .gap_1()
                .border_0()
                .rounded(px(metrics::CHIP_RADIUS))
                .bg(rgb(tone.fill))
                .text_color(rgb(tone.ink))
                .child(icon.glyph(tone.ink))
                .child(div().min_w_0().truncate().child(value.clone()))
                .child(Icon::Expanded.glyph(tone.ink));
            return Some(
                field_anatomy::row()
                    .mt(px(10.))
                    .debug_selector(move || format!("r4-config-field-row-{index}"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .debug_selector(move || format!("r4-field-heading-{index}"))
                                    .text_color(rgb(theme.muted))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .children(form.exact_control_reveal(&row.focus))
                                    .child(self.field_list(form, index, trigger, offered, cx))
                                    .children(self.result_switch(index, form, ui, cx)),
                            ),
                    ),
            );
        };
        let locale = ui.1;
        let several = form.rows.iter().filter(|row| row.active_local().is_some());
        let title = match several.count() {
            1 => locale.label(TITLE).to_owned(),
            _ => match locale {
                Locale::En => format!("Save the {} as", name.to_lowercase()),
                Locale::Vi => format!("Lưu {} với tên", name.to_lowercase()),
            },
        };
        let name = own.name.read(cx).value().to_owned();
        Some(
            field_anatomy::row()
                .mt(px(10.))
                .debug_selector(move || format!("r4-config-field-row-{index}"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_color(rgb(ui.0.muted))
                                .debug_selector(move || format!("own-result-title-{index}"))
                                .child(title),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_none()
                                .flex()
                                .items_center()
                                .rounded(px(metrics::CHIP_RADIUS))
                                .bg(rgb(tone.fill))
                                .pl_2()
                                .child(icon.glyph(tone.ink))
                                .child(
                                    div()
                                        .relative()
                                        .min_w(px(46.))
                                        .max_w(px(178.))
                                        .h(px(28.))
                                        .children(
                                            form.exact_control_reveal(&own.name.focus_handle(cx)),
                                        )
                                        .debug_selector(move || {
                                            format!("r4-config-local-name-{index}")
                                        })
                                        .child(
                                            div()
                                                .opacity(0.)
                                                .px(px(11.))
                                                .whitespace_nowrap()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(name),
                                        )
                                        .child(div().absolute().inset_0().child(own.name.clone())),
                                )
                                .children(self.result_switch(index, form, ui, cx)),
                        ),
                ),
        )
    }

    /// "Use an existing value" and the way back.
    pub(super) fn result_switch(
        &self,
        index: usize,
        form: &BindingForm,
        (theme, locale): (Theme, Locale),
        cx: &Context<Self>,
    ) -> Option<Div> {
        if self.file_busy || !form.result_can_change(index) {
            return None;
        }
        let row = &form.rows[index];
        let painted = row.new_local.as_ref()?.direct_focus.clone()?;
        let want_new = row.active_local().is_none();
        let label = locale.label(if want_new {
            Msg::Source("Make a new value", "Tạo giá trị mới")
        } else {
            Msg::Source("Use an existing value", "Dùng giá trị có sẵn")
        });
        let (click, key) = (painted.clone(), painted.clone());
        let stage =
            move |this: &mut Self, painted: &FocusHandle, w: &mut Window, c: &mut Context<Self>| {
                let intent = BindingChoiceIntent::LocalDestination(want_new);
                this.stage_binding_choice(index, painted, intent, w, c);
            };
        if !want_new && one_field::lists() {
            use crate::ui::menu::{self, Choice};
            let trigger = button(theme, &painted)
                .debug_selector(|| "r4-switch-result-destination".into())
                .track_focus(&painted)
                // Kit resolves both Enter and Space to Confirm on a popover.
                // Run the same command as the pointer menu, before the parent
                // can open a second menu and leave the new destination active.
                .on_action(
                    cx.listener(move |s, _: &gpui_component::dialog::Confirm, w, c| {
                        c.stop_propagation();
                        stage(s, &key, w, c);
                    }),
                )
                .aria_label(label)
                .size(px(24.))
                .p_0()
                .border_0()
                .bg(gpui::transparent_black())
                .child(Icon::Expanded.glyph(theme.muted));
            let owner = cx.entity().downgrade();
            let change = owner.clone();
            return Some(
                div()
                    .key_context(crate::ui::KIT_SURFACE)
                    .child(menu::choices(
                        format!("save-as-{index}"),
                        (trigger, &painted),
                        gpui::Anchor::TopRight,
                        form.open == Some(index),
                        vec![Some(Choice {
                            key: "existing".into(),
                            label: label.into(),
                            checked: false,
                        })],
                        move |open, w, c| {
                            let _ = change.update(c, |s, c| s.open_field_list(index, *open, w, c));
                        },
                        move |_, w, c| {
                            let owner = owner.clone();
                            let focus = click.clone();
                            let _ = owner.update(c, |s, _| s.field_list_is_done());
                            w.defer(c, move |w, c| {
                                let _ = owner.update(c, |s, c| stage(s, &focus, w, c));
                            });
                        },
                    )),
            );
        }
        Some(
            div().flex().child(
                button(theme, &painted)
                    .debug_selector(|| "r4-switch-result-destination".into())
                    .track_focus(&painted)
                    .key_context("ActivateChoice")
                    .aria_label(label)
                    .h(px(24.))
                    .px_1()
                    .border_color(gpui::transparent_black())
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.accent))
                    .when_else(
                        one_field::lists() && want_new,
                        |el| {
                            el.w(px(24.))
                                .border_0()
                                .tooltip(super::super::commands::tip(theme, label))
                                .child(Icon::Plus.glyph(theme.muted))
                        },
                        |el| el.child(label),
                    )
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                        stage(this, &key, w, c);
                    }))
                    .on_click(cx.listener(move |this, _, w, c| stage(this, &click, w, c))),
            ),
        )
    }
}
