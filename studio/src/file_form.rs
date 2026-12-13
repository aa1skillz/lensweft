//! Typed authoring only. A path is inert workflow data.
use super::*;
#[path = "csv_preview_view.rs"]
mod csv_preview_view;
use crate::catalog::{Field, file_action};
use lensweft_editor::{Binding, Bindings, Change, Id, Input, Scalar, Scope, Variable};

fn label(field: Field, locale: Locale) -> &'static str {
    locale.label(match field {
        Field::Input("path") => ["File path", "Đường dẫn tệp"],
        Field::Input("delimiter") => ["Delimiter (optional)", "Dấu phân cách (tùy chọn)"],
        Field::Output("exists") => ["Exists →", "Tồn tại →"],
        Field::Output("table") => ["Table →", "Bảng →"],
        Field::Input("encoding") => ["Encoding (optional)", "Bảng mã (tùy chọn)"],
        Field::Output("sha256") => ["SHA-256 →", "Mã SHA-256 →"],
        Field::Output("text") => ["Text →", "Văn bản →"],
        _ => unreachable!("file action projection"),
    })
}

fn notice(locale: Locale) -> &'static str {
    locale.label([
        "Editing only · File reading is unavailable",
        "Chỉ soạn thảo · Chưa hỗ trợ đọc tệp",
    ])
}

// Display a stable disambiguator only when the name alone cannot identify a variable.
fn variable_label(variable: &Variable, names: &HashMap<&str, usize>) -> String {
    if variable.name.trim().is_empty() {
        variable.id.as_str().to_owned()
    } else if names[variable.name.as_str()] > 1 {
        format!("{} · {}", variable.name, variable.id.as_str())
    } else {
        variable.name.clone()
    }
}

fn name_counts(vars: &[Variable]) -> HashMap<&str, usize> {
    let mut names = HashMap::new();
    for var in vars {
        *names.entry(var.name.as_str()).or_default() += 1;
    }
    names
}

struct Row {
    field: Field,
    input: Option<Entity<TextInput>>,
    choices: Vec<(Id, String)>,
    index: usize,
    focus: FocusHandle,
}

impl Row {
    fn new(
        field: Field,
        vars: &[Variable],
        current: Option<&Bindings>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut selected = None;
        let input = if let Field::Input(key) = field {
            let value = match current.and_then(|b| b.inputs.get(key)) {
                Some(Input::Variable(id)) => {
                    selected = Some(id);
                    ""
                }
                Some(Input::FilePath(s) | Input::Text(s)) => s,
                _ => "",
            };
            Some(cx.new(|cx| TextInput::single_line(theme, value, label(field, locale), cx)))
        } else {
            if let Field::Output(key) = field {
                selected = current.and_then(|b| b.outputs.get(key));
            }
            None
        };
        let names = name_counts(vars);
        let choices: Vec<_> = vars
            .iter()
            .filter(|v| match field {
                Field::Input("path") => v.scope == Scope::Input && v.ty == Scalar::FilePath,
                Field::Input(_) => v.scope == Scope::Input && v.ty == Scalar::Text,
                Field::Output(key) => {
                    let ty = if key == "exists" {
                        Scalar::Boolean
                    } else if key == "table" {
                        Scalar::DataTable
                    } else {
                        Scalar::Text
                    };
                    matches!(v.scope, Scope::Local | Scope::Output) && v.ty == ty
                }
            })
            .map(|v| (v.id.clone(), variable_label(v, &names)))
            .collect();
        let index = choices
            .iter()
            .position(|(id, _)| Some(id) == selected)
            .map_or(0, |n| n + 1);
        Self {
            field,
            input,
            choices,
            index,
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn literal(&self) -> Option<&Entity<TextInput>> {
        self.input.as_ref().filter(|_| self.index == 0)
    }
    fn selected(&self) -> Option<&(Id, String)> {
        self.index.checked_sub(1).and_then(|i| self.choices.get(i))
    }
    fn missing_destination(&self, locale: Locale) -> &'static str {
        locale.label(if self.field == Field::Output("exists") {
            [
                "No writable Boolean variable",
                "Thiếu biến Boolean có thể ghi",
            ]
        } else if self.field == Field::Output("table") {
            [
                "No writable DataTable variable",
                "Thiếu biến DataTable có thể ghi",
            ]
        } else {
            ["No writable Text variable", "Thiếu biến Text có thể ghi"]
        })
    }
    fn change(&self, locale: Locale, cx: &App) -> Result<Change, &'static str> {
        let variable = self.selected().map(|(id, _)| id.clone());
        match self.field {
            Field::Output(_) if self.choices.is_empty() => Err(self.missing_destination(locale)),
            Field::Output(key) => Ok(Change::Output {
                key: key.into(),
                value: Some(variable.ok_or_else(|| {
                    locale.label(if key == "exists" {
                        [
                            "Choose a Boolean destination.",
                            "Chọn biến đích kiểu Boolean.",
                        ]
                    } else if key == "table" {
                        [
                            "Choose a DataTable destination.",
                            "Chọn biến đích kiểu DataTable.",
                        ]
                    } else {
                        ["Choose a Text destination.", "Chọn biến đích kiểu Text."]
                    })
                })?),
            }),
            Field::Input(key) => {
                let value = if let Some(id) = variable {
                    Some(Input::Variable(id))
                } else {
                    let value = self.literal().unwrap().read(cx).value();
                    match key {
                        "path" if value.trim().is_empty() => {
                            return Err(locale.label(["Enter a file path.", "Nhập đường dẫn tệp."]));
                        }
                        "path" => Some(Input::FilePath(value.into())),
                        _ if value.is_empty() => None,
                        _ => Some(Input::Text(value.into())),
                    }
                };
                Ok(Change::Input {
                    key: key.into(),
                    value,
                })
            }
        }
    }
}

pub(super) struct FileForm {
    entry: &'static Entry,
    edit: Option<BindingTarget>,
    rows: Vec<Row>,
    pub(super) scroll: ScrollHandle,
}

impl FileForm {
    pub(super) fn edit_title(&self, locale: Locale) -> String {
        format!(
            "{} · {}",
            locale.label(["Edit binding", "Sửa liên kết"]),
            label(self.rows[0].field, locale)
        )
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.rows
            .iter()
            .filter_map(Row::literal)
            .any(|i| i.read(cx).is_composing())
    }
    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut controls = Vec::new();
        for row in &self.rows {
            if let Some(input) = row.literal() {
                controls.push(input.focus_handle(cx));
            }
            if !row.choices.is_empty() {
                controls.push(row.focus.clone());
            }
        }
        controls
    }
    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        if let Some(index) = self.rows.iter().position(|row| {
            row.focus.is_focused(window)
                || row
                    .literal()
                    .is_some_and(|input| input.focus_handle(cx).is_focused(window))
        }) {
            // The title and capability notice precede one scroll item per field.
            self.scroll.scroll_to_item(index + 2);
        }
    }

    pub(super) fn apply(
        &self,
        draft: &mut Draft,
        target: &Target,
        locale: Locale,
        cx: &App,
    ) -> Result<bool, &'static str> {
        let stale = locale.label([
            "Workflow changed. Reopen the form.",
            "Workflow đã thay đổi. Mở lại biểu mẫu.",
        ]);
        if let Some(edit) = &self.edit {
            let change = self.rows[0].change(locale, cx)?;
            if let Change::Input { key, value: None } = &change
                && let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.selected_node()
                && !node.bindings().inputs.contains_key(key)
            {
                return Ok(false);
            }
            return draft
                .set_binding(
                    edit,
                    Binding::Field {
                        action: self.entry.id.into(),
                        version: self.entry.version,
                        change,
                    },
                )
                .map_err(|_| stale);
        }
        let mut bindings = Bindings::default();
        for row in &self.rows {
            match row.change(locale, cx)? {
                Change::Input {
                    key,
                    value: Some(value),
                } => {
                    bindings.inputs.insert(key, value);
                }
                Change::Output {
                    key,
                    value: Some(value),
                } => {
                    bindings.outputs.insert(key, value);
                }
                _ => (),
            }
        }
        let action =
            Action::catalog(self.entry.id, self.entry.version, bindings).map_err(|_| stale)?;
        draft.insert_action(target, action).map_err(|_| stale)?;
        Ok(true)
    }
}

impl Studio {
    pub(super) fn configure_file(
        &mut self,
        entry: &'static Entry,
        field: Option<Field>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme();
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|p| p.searching() && !p.is_composing(cx))
        else {
            return;
        };
        let locale = picker.filter.locale;
        let (edit, current) = if field.is_some() {
            let Some(Node::Action {
                action: action @ Action::Catalog(node),
                ..
            }) = draft.selected_node()
            else {
                return;
            };
            if file_action(action).is_none_or(|e| e.id != entry.id) {
                return;
            }
            (draft.binding_target(), Some(node.bindings()))
        } else {
            (None, None)
        };
        let rows = entry
            .fields
            .iter()
            .copied()
            .filter(|f| field.is_none_or(|key| key == *f))
            .map(|f| Row::new(f, draft.document().variables(), current, theme, locale, cx))
            .collect();
        picker.phase = Phase::File(FileForm {
            entry,
            edit,
            rows,
            scroll: ScrollHandle::new(),
        });
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn cycle_file_choice(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::File(form) = &mut picker.phase else {
            return;
        };
        if form.composing(cx) {
            return;
        }
        let row = &mut form.rows[index];
        row.index = (row.index + 1) % (row.choices.len() + 1);
        picker.error = None;
        window.focus(&row.focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    pub(super) fn file_fields(
        &self,
        form: &FileForm,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = picker.filter.locale;
        let mut body = div()
            .id("file-fields")
            .track_scroll(&form.scroll)
            .min_h_0()
            .max_h(px(264.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(form.entry.title)),
            )
            .child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(notice(locale)),
            );
        for (i, row) in form.rows.iter().enumerate() {
            let name = label(row.field, locale);
            let mut line = div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .when(!form.editing(), |line| line.child(name));
            if !row.choices.is_empty() {
                let choice = row
                    .selected()
                    .map(|(_, name)| format!("{{{name}}}"))
                    .unwrap_or_else(|| {
                        if row.input.is_some() {
                            locale.label(["Value", "Giá trị"]).into()
                        } else {
                            locale.label(["Choose variable", "Chọn biến"]).into()
                        }
                    });
                line = line.child(
                    button(theme, ("file-choice", i))
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .key_context("ActivateChoice")
                        .track_focus(&row.focus)
                        .aria_label(format!("{name} · {choice}"))
                        .child(div().flex_1().truncate().child(choice))
                        .child(Icon::Right.glyph(theme.accent))
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.cycle_file_choice(i, w, cx)
                        }))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.cycle_file_choice(i, w, cx)),
                        ),
                );
            } else if row.input.is_none() {
                line = line.child(
                    div()
                        .text_color(rgb(theme.danger))
                        .child(row.missing_destination(locale)),
                );
            }
            if let Some(input) = row.literal() {
                line = line.child(div().flex_none().child(input.clone()));
            }
            body = body.child(line);
        }
        body.when_some(picker.error, |body, error| {
            body.child(
                div()
                    .id("file-error")
                    .role(Role::Alert)
                    .aria_label(error)
                    .text_color(rgb(theme.danger))
                    .child(error),
            )
        })
    }

    pub(super) fn file_properties(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        bindings: &Bindings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let message = notice(locale);
        #[cfg(all(test, target_os = "linux"))]
        let (message, controls) = if csv_step::eligible(draft) {
            (
                locale.label([
                    "Local test · Read only · 4 KiB max",
                    "Thử cục bộ · Chỉ đọc · Tối đa 4 KiB",
                ]),
                Some(self.step_controls(draft, theme, cx)),
            )
        } else {
            (message, None)
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(locale.label(entry.title)),
            )
            .child(div().text_color(rgb(theme.muted)).child(message));
        #[cfg(all(test, target_os = "linux"))]
        if let Some(controls) = controls {
            panel = panel.child(controls);
        }
        let names = name_counts(draft.document().variables());
        for (i, &field) in entry.fields.iter().enumerate() {
            let variable = |id: &Id| {
                draft
                    .document()
                    .variables()
                    .iter()
                    .find(|v| v.id == *id)
                    .map(|v| format!("{{{}}}", variable_label(v, &names)))
                    .unwrap_or_default()
            };
            let value = match field {
                Field::Input(key) => match bindings.inputs.get(key) {
                    Some(Input::Variable(id)) => variable(id),
                    Some(Input::FilePath(s) | Input::Text(s)) => s.clone(),
                    _ => locale.label(["Not set", "Chưa đặt"]).to_owned(),
                },
                Field::Output(key) => variable(&bindings.outputs[key]),
            };
            let name = label(field, locale);
            let open = move |this: &mut Studio, window: &mut Window, cx: &mut Context<Studio>| {
                if this.picker.is_some() {
                    return;
                }
                let Some(draft) = this.document.editable() else {
                    return;
                };
                let target = draft.target_after_selection();
                this.open_picker(
                    target,
                    this.scroll.bounds().center(),
                    Some(this.file_focus[i].clone()),
                    true,
                    window,
                    cx,
                );
                this.configure_file(entry, Some(field), window, cx);
            };
            panel = panel.child(name).child(
                button(theme, ("file-edit", i))
                    .debug_selector(move || format!("file-edit-{i}"))
                    .w_full()
                    .min_w_0()
                    .track_focus(&self.file_focus[i])
                    .px_2()
                    .key_context("ActivateChoice")
                    .aria_label(format!("{name} · {value}"))
                    .child(div().flex_1().min_w_0().truncate().child(value))
                    .child(Icon::Right.glyph(theme.accent))
                    .on_action(
                        cx.listener(move |this, _: &ActivateChoice, w, cx| open(this, w, cx)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| open(this, w, cx))),
            );
        }
        #[cfg(all(test, target_os = "linux"))]
        if draft.step.is_some() {
            return panel;
        }
        panel.when(entry.id == "csv.read" && entry.version == 1, |panel| {
            panel.child(csv_preview_view::panel(
                draft,
                bindings.outputs.get("table"),
                locale,
                theme,
                self.row_height(),
            ))
        })
    }
}
