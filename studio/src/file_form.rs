//! Typed authoring only. A path is inert workflow data.
use super::*;
#[path = "csv_preview_view.rs"]
mod csv_preview_view;
use crate::catalog::{Group, binding_label};
use lensweft_catalog::{Field, FieldType, Role as FieldRole};
use lensweft_editor::{
    Binding, Bindings, Change, EditError, Id, Input, Scalar, Scope, TextField, Variable,
};

#[derive(Clone, Copy)]
pub(super) enum FormMode {
    Insert,
    Single(&'static Field),
    All,
}

pub(super) fn required(field: TextField, locale: Locale) -> &'static str {
    locale.label(match field {
        TextField::Source => [
            "Enter source text or select a Text input.",
            "Nhập văn bản gốc hoặc chọn biến đầu vào Text.",
        ],
        TextField::Find => [
            "Enter text to find or select a Text input.",
            "Nhập chuỗi cần tìm hoặc chọn biến đầu vào Text.",
        ],
    })
}

fn label(field: &Field, locale: Locale) -> &'static str {
    locale.label(binding_label(field).expect("supported binding"))
}

fn notice(entry: &Entry, locale: Locale) -> &'static str {
    if entry.group == Group::Text {
        return locale.label([
            "Editing only · No execution",
            "Chỉ soạn thảo · Chưa hỗ trợ chạy",
        ]);
    }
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

// Describe only a binding already stored in the selected draft. No value,
// inferred producer, execution state or grant is added to the Properties view.
fn binding_relationship(
    variable: &Variable,
    field: &Field,
    locale: Locale,
) -> Option<&'static str> {
    variable.validate_reference(field).ok()?;
    match (&field.role, variable.scope) {
        (FieldRole::Input, Scope::Input) => {
            Some(locale.label(["From workflow input", "Từ đầu vào quy trình"]))
        }
        (FieldRole::Output, Scope::Local) => {
            Some(locale.label(["Target: local variable", "Đích: biến cục bộ"]))
        }
        (FieldRole::Output, Scope::Output) => {
            Some(locale.label(["Target: workflow output", "Đích: đầu ra quy trình"]))
        }
        _ => None,
    }
}

fn binding_display(
    field: &Field,
    bindings: &Bindings,
    variables: &[Variable],
    names: &HashMap<&str, usize>,
    locale: Locale,
) -> (String, Option<String>) {
    let input = if field.role == FieldRole::Input {
        bindings.inputs.get(field.key)
    } else {
        None
    };
    let reference = if field.role == FieldRole::Output {
        bindings.outputs.get(field.key)
    } else if let Some(Input::Variable(id)) = input {
        Some(id)
    } else {
        None
    };
    if let Some(id) = reference {
        if let Some(variable) = variables.iter().find(|v| v.id == *id)
            && let Some(scope) = binding_relationship(variable, field, locale)
        {
            let kind = match field.ty {
                FieldType::Text => "Text",
                FieldType::Boolean => "Boolean",
                FieldType::FilePath => "FilePath",
                FieldType::DataTable => "DataTable",
                _ => "",
            };
            let hint = if kind.is_empty() {
                scope.to_owned()
            } else {
                format!("{kind} · {scope}")
            };
            return (
                format!("{{{}}}", variable_label(variable, names)),
                Some(hint),
            );
        }
        return (
            locale
                .label(["Unavailable reference", "Không có tham chiếu hợp lệ"])
                .to_owned(),
            None,
        );
    }
    let value = match input {
        Some(Input::Text(s)) if s.is_empty() => {
            locale.label(["Empty text", "Văn bản rỗng"]).to_owned()
        }
        Some(Input::FilePath(s) | Input::Text(s)) => s.clone(),
        _ => locale.label(["Not set", "Chưa đặt"]).to_owned(),
    };
    (value, None)
}

struct NewLocal {
    ty: Scalar,
    name: Entity<TextInput>,
    toggle: FocusHandle,
    active: bool,
}

struct Row {
    field: &'static Field,
    input: Option<Entity<TextInput>>,
    choices: Vec<(Id, String)>,
    index: usize,
    focus: FocusHandle,
    new_local: Option<NewLocal>,
}

impl Row {
    fn new(
        field: &'static Field,
        vars: &[Variable],
        names: &HashMap<&str, usize>,
        current: Option<&Bindings>,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Self {
        let mut selected = None;
        let key = field.key;
        let input = if field.role == FieldRole::Input {
            let value = match current.and_then(|b| b.inputs.get(key)) {
                Some(Input::Variable(id)) => {
                    selected = Some(id);
                    ""
                }
                Some(Input::FilePath(s) | Input::Text(s)) => s,
                _ => "",
            };
            Some(cx.new(|cx| {
                let name = label(field, locale);
                if field.ty == FieldType::Text && field.required {
                    TextInput::multiline(theme, value, name, name, cx)
                } else {
                    TextInput::single_line(theme, value, name, cx)
                }
            }))
        } else {
            selected = current.and_then(|b| b.outputs.get(key));
            None
        };
        let choices: Vec<_> = vars
            .iter()
            .filter(|v| v.validate_reference(field).is_ok())
            .map(|v| (v.id.clone(), variable_label(v, names)))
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
            new_local: None,
        }
    }

    fn active_local(&self) -> Option<&NewLocal> {
        self.new_local.as_ref().filter(|local| local.active)
    }

    fn literal(&self) -> Option<&Entity<TextInput>> {
        self.input.as_ref().filter(|_| self.index == 0)
    }
    fn selected(&self) -> Option<&(Id, String)> {
        self.index.checked_sub(1).and_then(|i| self.choices.get(i))
    }
    fn missing_destination(&self, locale: Locale) -> &'static str {
        locale.label(if self.field.ty == FieldType::Boolean {
            [
                "No writable Boolean variable",
                "Thiếu biến Boolean có thể ghi",
            ]
        } else if self.field.ty == FieldType::DataTable {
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
        let key = self.field.key;
        match self.field.role {
            FieldRole::Output if self.choices.is_empty() => Err(self.missing_destination(locale)),
            FieldRole::Output => Ok(Change::Output {
                key: key.into(),
                value: Some(variable.ok_or_else(|| {
                    locale.label(if self.field.ty == FieldType::Boolean {
                        [
                            "Choose a Boolean destination.",
                            "Chọn biến đích kiểu Boolean.",
                        ]
                    } else if self.field.ty == FieldType::DataTable {
                        [
                            "Choose a DataTable destination.",
                            "Chọn biến đích kiểu DataTable.",
                        ]
                    } else {
                        ["Choose a Text destination.", "Chọn biến đích kiểu Text."]
                    })
                })?),
            }),
            FieldRole::Input => {
                let value = if let Some(id) = variable {
                    Some(Input::Variable(id))
                } else {
                    let value = self.literal().unwrap().read(cx).value();
                    match self.field.ty {
                        FieldType::FilePath if value.trim().is_empty() => {
                            return Err(locale.label(["Enter a file path.", "Nhập đường dẫn tệp."]));
                        }
                        FieldType::FilePath => Some(Input::FilePath(value.into())),
                        _ if !self.field.required && value.is_empty() => None,
                        _ => Some(Input::Text(value.into())),
                    }
                };
                Ok(Change::Input {
                    key: key.into(),
                    value,
                })
            }
            _ => unreachable!("unsupported binding role"),
        }
    }
}

pub(super) struct BindingForm {
    entry: &'static Entry,
    edit: Option<BindingTarget>,
    rows: Vec<Row>,
    pub(super) scroll: ScrollHandle,
}

impl BindingForm {
    pub(super) fn edit_title(&self, locale: Locale) -> String {
        if self.rows.len() > 1 {
            return locale
                .label(["Edit all fields", "Sửa tất cả trường"])
                .into();
        }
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
            .filter_map(|row| {
                row.literal()
                    .or_else(|| row.active_local().map(|local| &local.name))
            })
            .any(|i| i.read(cx).is_composing())
    }
    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut controls = Vec::new();
        for row in &self.rows {
            if let Some(input) = row.literal() {
                controls.push(input.focus_handle(cx));
            }
            if !row.choices.is_empty() && row.active_local().is_none() {
                controls.push(row.focus.clone());
            }
            if let Some(local) = &row.new_local {
                controls.push(local.toggle.clone());
                if local.active {
                    controls.push(local.name.focus_handle(cx));
                }
            }
        }
        controls
    }
    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        if let Some(index) = self.rows.iter().position(|row| {
            row.focus.is_focused(window)
                || row.new_local.as_ref().is_some_and(|local| {
                    local.toggle.is_focused(window)
                        || (local.active && local.name.focus_handle(cx).is_focused(window))
                })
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
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Result<bool, &'static str> {
        let stale = locale.label([
            "Workflow changed. Reopen the form.",
            "Workflow đã thay đổi. Mở lại biểu mẫu.",
        ]);
        for row in &self.rows {
            if let Some(input) = row.literal()
                && let Some(blank) = TextField::blank(
                    self.entry.id,
                    self.entry.version,
                    row.field.key,
                    input.read(cx).value(),
                )
            {
                window.focus(&input.focus_handle(cx), cx);
                self.reveal_focus(window, cx);
                return Err(required(blank, locale));
            }
        }
        if let Some(edit) = &self.edit
            && self.rows.len() == 1
        {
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
        let mut local = None;
        for row in &self.rows {
            if let Some(destination) = row.active_local() {
                let variable = draft.local_variable(
                    draft.document().revision(),
                    destination.name.read(cx).value(),
                    destination.ty,
                );
                bindings
                    .outputs
                    .insert(row.field.key.into(), variable.id.clone());
                local = Some((variable, destination));
                continue;
            }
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
        if let Some(edit) = &self.edit {
            let Action::Catalog(node) = action else {
                return Err(stale);
            };
            return draft
                .set_binding(edit, Binding::Catalog(node))
                .map_err(|_| stale);
        }
        if let Some((variable, destination)) = local {
            draft
                .insert_action_with_local(target, action, variable)
                .map_err(|error| {
                    if error == EditError::InvalidVariableName {
                        window.focus(&destination.name.focus_handle(cx), cx);
                        self.reveal_focus(window, cx);
                        locale.label([
                            "Enter a unique local variable name without control characters.",
                            "Nhập tên biến cục bộ duy nhất và không chứa ký tự điều khiển.",
                        ])
                    } else {
                        stale
                    }
                })?;
        } else {
            draft.insert_action(target, action).map_err(|_| stale)?;
        }
        Ok(true)
    }
}

impl Studio {
    pub(super) fn configure_bindings(
        &mut self,
        entry: &'static Entry,
        mode: FormMode,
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
        let (edit, current) = if !matches!(mode, FormMode::Insert) {
            let Some(Node::Action {
                action: action @ Action::Catalog(node),
                ..
            }) = draft.selected_node()
            else {
                return;
            };
            if (action.id(), action.version()) != (entry.id, entry.version) {
                return;
            }
            (draft.binding_target(), Some(node.bindings()))
        } else {
            (None, None)
        };
        let vars = draft.document().variables();
        let names = name_counts(vars);
        let rows: Vec<_> = entry
            .fields()
            .filter(|f| match mode {
                FormMode::Single(key) => key.role == f.role && key.key == f.key,
                _ => true,
            })
            .map(|f| {
                let mut row = Row::new(f, vars, &names, current, theme, locale, cx);
                if matches!(mode, FormMode::Insert)
                    && matches!(
                        (entry.id, entry.version),
                        ("text.trim" | "text.replace" | "text.sanitize_filename", 1)
                    )
                    && matches!((f.role, &f.ty), (FieldRole::Output, FieldType::Text))
                {
                    row.new_local = Some(NewLocal {
                        ty: Scalar::Text,
                        name: cx.new(|cx| {
                            TextInput::single_line(
                                theme,
                                "",
                                locale.label(["Local variable name", "Tên biến cục bộ"]),
                                cx,
                            )
                        }),
                        toggle: cx.focus_handle().tab_stop(true),
                        active: false,
                    });
                }
                row
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        picker.phase = Phase::Bindings(BindingForm {
            entry,
            edit,
            rows,
            scroll: ScrollHandle::new(),
        });
        window.focus(&picker.phase.focus_handle(cx), cx);
        cx.notify();
    }

    fn cycle_binding_choice(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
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

    fn toggle_new_binding_local(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        if form.composing(cx) {
            return;
        }
        let Some(local) = &mut form.rows[index].new_local else {
            return;
        };
        local.active = !local.active;
        let focus = if local.active {
            local.name.focus_handle(cx)
        } else {
            local.toggle.clone()
        };
        picker.error = None;
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    pub(super) fn binding_fields(
        &self,
        form: &BindingForm,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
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
                    .child(notice(form.entry, locale)),
            );
        for (i, row) in form.rows.iter().enumerate() {
            let name = label(row.field, locale);
            let mut line = div()
                .flex()
                .flex_col()
                .flex_none()
                .gap_1()
                .when(!form.editing() || form.rows.len() > 1, |line| {
                    line.child(name)
                });
            if !row.choices.is_empty() && row.active_local().is_none() {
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
                            this.cycle_binding_choice(i, w, cx)
                        }))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.cycle_binding_choice(i, w, cx)),
                        ),
                );
            } else if row.input.is_none() && row.new_local.is_none() {
                line = line.child(
                    div()
                        .text_color(rgb(theme.danger))
                        .child(row.missing_destination(locale)),
                );
            }
            if let Some(local) = &row.new_local {
                let caption = if local.active {
                    locale.label(["Don’t create a variable", "Không tạo biến mới"])
                } else {
                    locale.label(["Create local Text variable", "Tạo biến Text cục bộ"])
                };
                line = line.child(
                    button(theme, ("binding-new-local", i))
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .key_context("ActivateChoice")
                        .track_focus(&local.toggle)
                        .aria_label(format!("{name} · {caption}"))
                        .child(caption)
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, cx| {
                            this.toggle_new_binding_local(i, w, cx)
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.toggle_new_binding_local(i, w, cx)
                        })),
                );
                if local.active {
                    line = line.child(div().flex_none().child(local.name.clone()));
                }
            }
            if let Some(input) = row.literal() {
                line = line.child(div().flex_none().child(input.clone()));
            }
            body = body.child(line);
        }
        body
    }

    pub(super) fn binding_properties(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        bindings: &Bindings,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let message = notice(entry, locale);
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
        for (i, field) in entry.fields().enumerate() {
            let (value, relationship) = binding_display(
                field,
                bindings,
                draft.document().variables(),
                &names,
                locale,
            );
            let name = label(field, locale);
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                this.edit_fields(
                    entry,
                    FormMode::Single(field),
                    this.file_focus[i].clone(),
                    w,
                    c,
                );
            };
            panel = panel.child(name).child(
                button(theme, ("file-edit", i))
                    .debug_selector(move || format!("file-edit-{i}"))
                    .w_full()
                    .min_w_0()
                    .track_focus(&self.file_focus[i])
                    .px_2()
                    .key_context("ActivateChoice")
                    .aria_label(relationship.as_deref().map_or_else(
                        || format!("{name} · {value}"),
                        |hint| format!("{name} · {value} · {hint}"),
                    ))
                    .child(div().flex_1().min_w_0().truncate().child(value))
                    .child(Icon::Right.glyph(theme.accent))
                    .on_action(
                        cx.listener(move |this, _: &ActivateChoice, w, cx| open(this, w, cx)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| open(this, w, cx))),
            );
            if let Some(hint) = relationship {
                panel = panel.child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(hint),
                );
            }
        }
        if entry.group == Group::Text {
            let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
                this.edit_fields(entry, FormMode::All, this.edit_all_focus.clone(), w, c);
            };
            let title = locale.label(["Edit all fields…", "Sửa tất cả trường…"]);
            panel = panel.child(
                button(theme, "edit-all-fields")
                    .debug_selector(|| "edit-all-fields".into())
                    .track_focus(&self.edit_all_focus)
                    .key_context("ActivateChoice")
                    .aria_label(title)
                    .child(title)
                    .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| open(this, w, c)))
                    .on_click(cx.listener(move |this, _, w, c| open(this, w, c))),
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

    pub(super) fn edit_fields(
        &mut self,
        entry: &'static Entry,
        mode: FormMode,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.is_some() {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        self.open_picker(
            draft.target_after_selection(),
            self.scroll.bounds().center(),
            Some(restore),
            true,
            window,
            cx,
        );
        self.configure_bindings(entry, mode, window, cx);
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "binding_form_test.rs"]
mod tests;
