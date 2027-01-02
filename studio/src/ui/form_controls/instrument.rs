//! Compose the actual binding controls. No second buffer or commit path.
use super::*;
use crate::input::StageInk;
use crate::style::Family;

pub(super) fn profile(id: &str, version: u32) -> Mounted {
    match (id, version) {
        ("date.add", 1) => DATE,
        ("pdf.extract_pages", 1) => Mounted(&["path", "pages", "destination", "collision"]),
        ("pdf.split", 1) => Mounted(&["path", "pages", "folder", "collision"]),
        ("pdf.merge", 1) => Mounted(&["files", "path", "collision"]),
        ("csv.write", 1) => Mounted(&["table", "path", "collision"]),
        ("excel.read_file", 1) => Mounted(&["path", "sheet", "range"]),
        ("file.read_text", 1) => Mounted(&["path", "encoding"]),
        ("file.exists", 1) => Mounted(&["path"]),
        ("system.wait", 2) => AMOUNT,
        ("number.compare", 1) => COMPARE,
        ("text.trim" | "text.sanitize_filename", 1) => Mounted(&["text"]),
        ("text.replace", 1) => Mounted(&["text", "from", "to"]),
        ("text.case", 1) => Mounted(&["text", "mode"]),
        ("text.split", 1) => Mounted(&["text", "delimiter"]),
        ("text.compare", 1) => Mounted(&["left", "operator", "right"]),
        ("system.confirm", 2) => Mounted(&["message"]),
        ("system.notify", 1) => Mounted(&["title", "message"]),
        ("system.log", 1) => Mounted(&["message"]),
        _ => lensweft_editor::scalar_ops::ScalarOperation::from_identity(id, version)
            .filter(|op| *op != lensweft_editor::scalar_ops::ScalarOperation::Compare)
            .map(|op| Mounted(op.input_keys()))
            .unwrap_or_default(),
    }
}

pub(in crate::studio::file_form) fn prepare(
    form: &BindingForm,
    locale: Locale,
    cx: &mut Context<Studio>,
) {
    if !one_field::lists() || form.batch.is_some() {
        return;
    }
    let id = form.entry.id;
    let fields = profile(id, form.entry.version);
    let pattern = |key| {
        form.rows
            .iter()
            .find(|r| r.field.key == key && r.field.role == FieldRole::Input)?
            .literal()
            .map(|input| StageInk::Pattern(input.downgrade()))
    };
    for row in form.rows.iter().filter(|r| fields.mounts(r.field)) {
        let Some(input) = &row.input else { continue };
        let ink = match (id, row.field.key) {
            ("text.trim", "text") => StageInk::Trim,
            ("text.replace", "text") => pattern("from").unwrap_or(StageInk::Main),
            ("text.split", "text") => pattern("delimiter").unwrap_or(StageInk::Main),
            ("text.sanitize_filename", "text") => StageInk::Filename,
            (_, "text" | "title" | "message") => StageInk::Main,
            _ if id.starts_with("number.") && id != "number.compare" => StageInk::Integer(locale),
            _ => StageInk::Plain,
        };
        input.entity().update(cx, |input, _| input.stage_ink(ink));
    }
}

pub(super) struct Instrument<'a, 'b> {
    pub window: &'a Window,
    pub studio: &'a Studio,
    pub form: &'a BindingForm,
    pub locale: Locale,
    pub t: Theme,
    pub errors: Errors<'a>,
    pub cx: &'a Context<'b, Studio>,
}

impl Instrument<'_, '_> {
    pub fn row(&self, key: &str) -> Option<(usize, &Row)> {
        self.form
            .rows
            .iter()
            .enumerate()
            .find(|(_, r)| r.field.key == key && r.field.role == FieldRole::Input)
    }
    pub fn text(&self, key: &str) -> Option<&str> {
        let (_, row) = self.row(key)?;
        if row.selected().is_some() {
            return None;
        }
        if let Some(value) = row.option() {
            return Some(value);
        }
        let input = row.literal()?.read(self.cx);
        (!input.is_composing()).then(|| input.value())
    }
    pub fn output(&self) -> String {
        self.form
            .made_words(self.cx)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                self.locale
                    .label(Msg::Source("Result", "Kết quả"))
                    .to_owned()
            })
    }
    pub fn field(&self, key: &str) -> Option<Div> {
        self.field_with(key, None)
    }

    pub fn field_with(&self, key: &str, display: Option<AnyElement>) -> Option<Div> {
        let (i, row) = self.row(key)?;
        let (cx, t, locale, form) = (self.cx, self.t, self.locale, self.form);
        let name = form_label(form.entry, row.field, locale);
        if let Some(view) = segments(form, i, locale, t, cx) {
            let mut controls = line().group("logic-operand").w_full().gap(px(3.)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(move || format!("segments-body-{i}"))
                    .child(view),
            );
            if !row.choices.is_empty() {
                let offered = self
                    .studio
                    .offered(form, i, locale)
                    .into_iter()
                    .filter(|(p, _)| matches!(p, one_field::Picked::Data(_)))
                    .collect();
                // A list normally fills a choice row. Beside the segments it
                // owns only the width of the data button.
                let data = self.studio.field_list(
                    form,
                    i,
                    Studio::data_button(button_base(t, ("boolean-data", i)), t, locale)
                        .when(form.list_is_open(i), |d| d.track_focus(&row.focus))
                        .debug_selector(move || format!("logic-data-{i}")),
                    offered,
                    cx,
                );
                controls = controls.child(data.flex_none().w(px(26.)).when(
                    !form.list_is_open(i) && !row.focus.is_focused(self.window),
                    |d| {
                        d.opacity(0.)
                            .group_hover("logic-operand", |d| d.opacity(1.))
                    },
                ));
            }
            return Some(
                div()
                    .min_w_0()
                    .on_key_down(cx.listener(move |s, e, w, c| s.data_by_key(i, e, w, c)))
                    .child(controls)
                    .children(self.errors.at(key)),
            );
        }
        let input = row.shown_input();
        let mut offered = self.studio.offered(form, i, locale);
        let literal = input.is_some();
        let yes_no = |value| {
            locale.label(if value {
                Msg::Source("Yes", "Có")
            } else {
                Msg::Source("No", "Không")
            })
        };
        if row.field.ty == FieldType::Boolean {
            for (item, words) in &mut offered {
                if let one_field::Picked::Fixed(i @ (1 | 2)) = item {
                    *words = yes_no(*i == 1).into();
                }
            }
        }
        let mut cell = div().min_w_0().relative().flex_none().w_full();
        if let Some(input) = input {
            cell = cell
                .children(form.exact_control_reveal(&input.focus_handle(cx)))
                .child(match display {
                    Some(display) if !offered.is_empty() => div()
                        .pr(px(36.))
                        .min_w_0()
                        .child(display)
                        .into_any_element(),
                    Some(display) => display,
                    None => input.clone().into_any_element(),
                });
        }
        if !offered.is_empty() {
            let trigger = button_base(t, ("stage-choice", i))
                .track_focus(&row.focus)
                .aria_label(name)
                .debug_selector(move || format!("r4-config-choice-{i}"));
            let trigger = if literal {
                Studio::data_button(trigger, t, locale)
                    .rounded_md()
                    .bg(rgb(t.tone(Family::Text).fill))
            } else {
                let selected = row.selected();
                let label: SharedString = if let Some(label) = selected_label(self.studio, row) {
                    label.into()
                } else if row.field.ty == FieldType::Boolean && row.option().is_some() {
                    yes_no(row.option() == Some("true")).into()
                } else {
                    row.fixed_title(form.entry.id, row.index, locale)
                };
                let tone = t.tone(match row.field.ty {
                    FieldType::Boolean => Family::Logic,
                    FieldType::DataTable => Family::Table,
                    FieldType::FilePath | FieldType::FolderPath => Family::File,
                    _ => Family::Text,
                });
                trigger
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .gap_1()
                    .justify_between()
                    .border_0()
                    .bg(rgb(if selected.is_some() {
                        tone.fill
                    } else {
                        t.panel
                    }))
                    .text_color(rgb(if selected.is_some() { tone.ink } else { t.ink }))
                    .child(field_anatomy::held(label, None, t))
                    .child("⌄")
            };
            let list = self.studio.field_list(form, i, trigger, offered, cx);
            cell = cell.child(if literal {
                div().absolute().right(px(4.)).top(px(5.)).child(list)
            } else {
                list
            });
        } else if !literal {
            return None;
        }
        Some(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .debug_selector(move || format!("r4-config-field-row-{i}"))
                .on_key_down(
                    cx.listener(move |studio, event, w, c| studio.data_by_key(i, event, w, c)),
                )
                .child(cell)
                .children(self.errors.at(key)),
        )
    }
}

pub(super) fn column() -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .flex_none()
        .gap(px(18.))
        .w_full()
}
pub(super) fn line() -> Div {
    div().flex().items_center().min_w_0().gap(px(8.))
}
pub(super) fn answer() -> Div {
    div()
        .min_w_0()
        .pl_0()
        .text_size(px(23.))
        .line_height(px(30.))
        .max_h(px(90.))
        .overflow_hidden()
        .whitespace_normal()
        .font_weight(FontWeight::SEMIBOLD)
}
