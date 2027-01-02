//! A field that nothing in the workflow can fill yet says in one line what it
//! waits for, and goes to a step that makes it.
use super::*;
use crate::parts::{Button, Density, Parts};

/// What a value of this type is called, and the step that makes one.
fn made_by(ty: &FieldType) -> Option<(Msg, &'static str)> {
    let (en, vi, maker) = match ty {
        FieldType::DataTable => ("a table", "một bảng", "csv.read"),
        FieldType::List => ("a list", "một danh sách", "text.split"),
        FieldType::JSON => ("JSON data", "dữ liệu JSON", "data.parse_json"),
        FieldType::Record => ("a row of a table", "một dòng của bảng", "data.lookup"),
        FieldType::FilePath => ("a file", "một tệp", "system.choose_file"),
        FieldType::FolderPath => ("a folder", "một thư mục", "system.choose_folder"),
        FieldType::BrowserSession => ("an open browser", "trình duyệt đang mở", "browser.launch"),
        FieldType::ExcelSession => ("an open workbook", "sổ Excel đang mở", "excel.open"),
        FieldType::WordSession => ("an open document", "tài liệu đang mở", "word.open"),
        FieldType::Date => ("a date", "một ngày", "date.now"),
        _ => return None,
    };
    Some((Msg::Source(en, vi), maker))
}

fn type_takes_a_result(ty: &FieldType) -> bool {
    matches!(
        ty,
        FieldType::List
            | FieldType::BrowserSession
            | FieldType::ExcelSession
            | FieldType::WordSession
    )
}

pub(super) fn takes_a_result(field: &Field) -> bool {
    csv_write_table_field(field) || type_takes_a_result(&field.ty)
}

/// What the field waits for, in one line.
pub(in crate::studio) fn needs(ty: &FieldType, locale: Locale) -> Option<String> {
    let what = locale.label(made_by(ty)?.0);
    Some(match (locale, type_takes_a_result(ty)) {
        (Locale::En, true) => format!("Needs {what} from an earlier step."),
        (Locale::Vi, true) => format!("Cần {what} từ một bước đứng trước."),
        (Locale::En, false) => {
            format!("Needs {what} that comes in with the run. Make it in Data, under Inputs.")
        }
        (Locale::Vi, false) => {
            format!("Cần {what} đưa vào khi chạy. Tạo trong Dữ liệu, mục Đầu vào.")
        }
    })
}

/// The step before this one that would fill the field.
pub(in crate::studio) fn offer(ty: &FieldType) -> Option<&'static Entry> {
    offer_value(ty, type_takes_a_result(ty))
}

pub(super) fn offer_for_field(field: &Field) -> Option<&'static Entry> {
    offer_value(&field.ty, takes_a_result(field))
}

fn offer_value(ty: &FieldType, takes_a_result: bool) -> Option<&'static Entry> {
    let (_, id) = made_by(ty).filter(|_| takes_a_result)?;
    let offered = crate::catalog::Filter::default().results(id);
    let runs = |entry: &&Entry| entry.id == id && entry.can_insert();
    offered.into_iter().find(runs)
}

impl Row {
    /// It takes a value of the workflow and nothing else, and there is none.
    pub(super) fn waits_for_a_value(&self) -> bool {
        self.field.role != FieldRole::Output
            && self.choices.is_empty()
            && self.input.is_none()
            && self.options.is_empty()
            && self.collision.is_none()
            && self.projection.is_none()
            && self.web_connection.is_none()
            && self.browser_target.is_none()
            && self.new_local.is_none()
            && !month_boundary_field(self.field)
            && !browser_wait_condition(self.field)
            && !saved_file_write_text_path::is_encoding_field(self.field)
    }
}

impl Studio {
    pub(super) fn needed_first(
        &self,
        index: usize,
        row: &Row,
        (theme, locale): (Theme, Locale),
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !row.waits_for_a_value() {
            return None;
        }
        let field = row.field;
        let words = if csv_write_table_field(field) {
            locale
                .label(Msg::Source(
                    "Needs a table from an earlier step or a workflow input.",
                    "Cần bảng từ một bước đứng trước hoặc đầu vào quy trình.",
                ))
                .to_owned()
        } else {
            needs(&field.ty, locale)?
        };
        let maker = offer_for_field(field);
        Some(
            div()
                .debug_selector(move || format!("needed-first-{index}"))
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .id(("needed-first", index))
                        .role(Role::Note)
                        .aria_label(words.clone())
                        .text_color(rgb(theme.muted))
                        .child(words),
                )
                .children(maker.map(|entry| {
                    self.add_first_button(index, entry, &row.focus, (theme, locale), cx)
                })),
        )
    }

    pub(in crate::studio) fn add_first_button(
        &self,
        index: usize,
        entry: &'static Entry,
        focus: &FocusHandle,
        (theme, locale): (Theme, Locale),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = locale.label(entry.title);
        let label = match locale {
            Locale::En => format!("Add “{title}” first"),
            Locale::Vi => format!("Thêm “{title}” trước"),
        };
        Parts::new(theme, Density::Compact)
            .action(("add-first", index), Button::Secondary, label.clone())
            .debug_selector(move || format!("add-first-{index}"))
            .track_focus(focus)
            .max_w_full()
            .child(div().truncate().child(label))
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.add_first(entry, window, cx);
            }))
    }

    /// The step that is needed goes where the one that needs it would go.
    fn add_first(&mut self, entry: &'static Entry, window: &mut Window, cx: &mut Context<Self>) {
        let picker = self.picker.as_ref();
        let place = picker.map(|picker| Box::new(picker.target.clone()));
        let next = crate::studio::form_leaving::Destination::Action(entry, place);
        self.leave_form(next, window, cx);
    }
}
