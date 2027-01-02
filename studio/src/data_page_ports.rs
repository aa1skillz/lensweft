//! Typed Input and Output operations on the current Data draft.
use super::*;
use crate::ui::form_controls::field::{Draft as FieldDraft, Field, FieldEditor, Literal};
use crate::ui::parts::{Button, Density, Parts, Surface};
use gpui::{AccessibleAction, ContentMask, PromptButton, PromptLevel};
use gpui_component::{
    Sizable,
    button::{Button as KitButton, ButtonVariants},
    calendar::{Calendar, CalendarEvent, CalendarState, Matcher},
    popover::Popover,
};
use lensweft_editor::workflow::DraftEditError;
use lensweft_editor::{Command, EditError, SavedValue, WORKFLOW_INPUT_TYPES};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use view::say;

fn port_line(
    parts: Parts,
    id: &'static str,
    label: &'static str,
    words: &'static str,
    field: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Group)
        .aria_label(label)
        .flex()
        .items_center()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(parts.caption(words).w(px(68.)).flex_none())
        .child(div().flex_1().min_w_0().child(field))
}

const NARROW_PORT_FORM: f32 = 300.;

const OUTPUT_TYPES: &[Scalar] = &[
    Scalar::Text,
    Scalar::Boolean,
    Scalar::Integer,
    Scalar::Date,
    Scalar::DataTable,
    Scalar::FilePath,
    Scalar::FolderPath,
    Scalar::Record,
    Scalar::Json,
    Scalar::List,
];

#[derive(Clone, Copy)]
pub(super) enum Port {
    Input,
    Output,
}

impl Port {
    pub(super) fn of(scope: Scope) -> Option<Self> {
        match scope {
            Scope::Input => Some(Self::Input),
            Scope::Output => Some(Self::Output),
            Scope::Local => None,
        }
    }

    fn title(self, locale: Locale) -> &'static str {
        match self {
            Self::Input => say(locale, "Add input", "Thêm đầu vào"),
            Self::Output => say(locale, "Add output", "Thêm đầu ra"),
        }
    }

    pub(super) fn purpose(self, locale: Locale) -> &'static str {
        match self {
            Self::Input => say(
                locale,
                "Values supplied to the workflow.",
                "Giá trị cung cấp cho quy trình.",
            ),
            Self::Output => say(
                locale,
                "Results returned by the workflow.",
                "Kết quả do quy trình trả về.",
            ),
        }
    }

    fn name_label(self, locale: Locale) -> &'static str {
        match self {
            Self::Input => say(locale, "Input name", "Tên đầu vào"),
            Self::Output => say(locale, "Output name", "Tên đầu ra"),
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Input => 0,
            Self::Output => 1,
        }
    }

    fn kinds(self) -> &'static [Scalar] {
        match self {
            Self::Input => &WORKFLOW_INPUT_TYPES,
            Self::Output => OUTPUT_TYPES,
        }
    }
}

pub(super) struct AddPort {
    port: Port,
    pin: DraftPin,
    name: PortText,
    ty: Scalar,
    refusal: Option<Msg>,
    default: Option<PortDefault>,
    default_refusal: Option<Msg>,
    default_toggle: FocusHandle,
    default_boolean: [FocusHandle; 2],
    group: FocusHandle,
    last_focus: FocusHandle,
    scroll: ScrollHandle,
    kind_focus: FocusHandle,
    kind_picker: Option<KindPicker>,
    apply: FocusHandle,
    cancel: FocusHandle,
}

struct KindPicker {
    cursor: usize,
    scroll: ScrollHandle,
    search: String,
    last_key: Option<Instant>,
    exit: Option<Task<()>>,
}

impl AddPort {
    fn kind_open(&self) -> bool {
        self.kind_picker
            .as_ref()
            .is_some_and(|picker| picker.exit.is_none())
    }

    pub(super) fn remember_focus(&mut self, window: &Window, cx: &App) {
        if self.kind_open() {
            self.last_focus = self.kind_focus.clone();
        } else if self.group.contains_focused(window, cx)
            && let Some(focus) = window.focused(cx)
        {
            self.last_focus = focus;
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Studio>) {
        window.focus(&self.last_focus, cx);
        self.reveal_focus(cx);
    }

    pub(super) fn reveal_focus(&self, cx: &App) {
        let focus = match &self.default {
            Some(PortDefault::Typed(field) | PortDefault::Date(field, _, _)) => {
                field.input.focus_handle(cx)
            }
            Some(PortDefault::Number(editor, _)) => editor.read(cx).number_focus(cx),
            _ => return,
        };
        if self.last_focus == focus {
            self.scroll.scroll_to_bottom();
        }
    }
}

enum PortDefault {
    Boolean(bool),
    Typed(PortText),
    Number(Entity<FieldEditor>, Subscription),
    Date(PortText, Entity<CalendarState>, Subscription),
}

#[derive(Clone, Copy)]
enum DefaultChoice {
    None,
    Boolean(bool),
    Typed,
}

struct PortText {
    input: Entity<TextInput>,
    current: String,
    undo: VecDeque<String>,
    redo: Vec<String>,
    _watch: Subscription,
}

impl PortText {
    fn new(input: Entity<TextInput>, current: String, watch: Subscription) -> Self {
        Self {
            input,
            current,
            undo: VecDeque::new(),
            redo: Vec::new(),
            _watch: watch,
        }
    }

    fn change(&mut self, cx: &App) {
        let value = self.input.read(cx).value();
        if value != self.current {
            const LIMIT: usize = 32;
            if self.undo.len() == LIMIT {
                self.undo.pop_front();
            }
            self.undo
                .push_back(std::mem::replace(&mut self.current, value.to_owned()));
            self.redo.clear();
        }
    }

    fn history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Studio>) {
        if self.input.read(cx).is_composing() {
            return;
        }
        let value = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        if let Some(value) = value {
            let prior = std::mem::replace(&mut self.current, value);
            if redo {
                self.undo.push_back(prior);
            } else {
                self.redo.push(prior);
            }
            self.input.update(cx, |input, cx| {
                input.restore_value(&self.current, window, cx)
            });
        }
    }
}

pub(super) fn input_source(ty: Scalar, locale: Locale) -> &'static str {
    match ty {
        ty if SavedValue::TYPES.contains(&ty) => say(
            locale,
            "Runs can ask for this value when a step uses it.",
            "Lượt chạy có thể hỏi giá trị này khi có bước sử dụng.",
        ),
        Scalar::FilePath | Scalar::FolderPath => say(
            locale,
            "A file or folder choice can supply this input for supported steps.",
            "Có thể chọn tệp hoặc thư mục cho đầu vào này ở các bước được hỗ trợ.",
        ),
        _ => say(
            locale,
            "This type is unavailable in the Run input form.",
            "Kiểu này không có trong biểu mẫu đầu vào khi chạy.",
        ),
    }
}

fn output_name(document: &WorkflowDocument, base: &str) -> String {
    let names: HashSet<_> = document
        .variables()
        .iter()
        .map(|v| v.name.trim().to_lowercase())
        .collect();
    std::iter::once(base.to_owned())
        .chain((2..).map(|number| format!("{base} {number}")))
        .find(|name| !names.contains(&name.to_lowercase()))
        .expect("a finite list of declarations leaves an available name")
}

impl Studio {
    #[cfg(test)]
    pub(in crate::studio) fn add_port_type_test_state(&self) -> (Scalar, bool, bool) {
        let form = self
            .data
            .0
            .as_ref()
            .and_then(|page| page.port_form.as_ref())
            .expect("the Data port form should be open");
        (form.ty, form.kind_open(), form.default.is_some())
    }

    pub(super) fn add_port_button(
        &self,
        page: &Page,
        port: Port,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = match port {
            Port::Input => "data-add-input",
            Port::Output => "data-add-output",
        };
        let label = port.title(self.locale);
        let first = matches!(port, Port::Input)
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.document().variables().is_empty());
        let button = Parts::new(theme, Density::Compact)
            .button(
                id,
                if first { Button::Primary } else { Button::Icon },
                label,
                Some(Icon::Plus),
            )
            .aria_label(label)
            .aria_description(port.purpose(self.locale))
            .tooltip(rail::status_tip(
                theme,
                &format!("{label}. {}", port.purpose(self.locale)),
            ))
            .flex_none()
            .debug_selector(move || id.into())
            .track_focus(&page.add_ports[port.index()]);
        in_memory_run::pressed(button, cx, move |s, w, c| s.begin_add_port(port, w, c))
    }

    fn begin_add_port(&mut self, port: Port, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || self.saved_value_holds(window, cx) {
            return;
        }
        let theme = self.theme();
        let (Some(pin), Some(draft), Some(page)) = (
            DraftPin::current(self),
            self.document.editable(),
            self.data.0.as_mut(),
        ) else {
            return;
        };
        let locale = self.locale;
        let label = port.name_label(locale);
        let suggested = match port {
            Port::Input => String::new(),
            Port::Output => output_name(draft.document(), say(locale, "Output", "Đầu ra")),
        };
        let name = cx.new(|cx| {
            let mut input = TextInput::single_line(theme, "", label, cx)
                .with_offered_value(&suggested)
                .for_a_form(12.);
            input.set_inline_slot(true);
            input
        });
        let watch = TextInput::observe_committed_changes(&name, cx, |s, cx| {
            if let Some(form) = s.data.0.as_mut().and_then(|page| page.port_form.as_mut()) {
                form.name.change(cx);
                form.refusal = None;
            }
            cx.notify();
        });
        let stop = || cx.focus_handle().tab_stop(true);
        let focus = name.focus_handle(cx);
        page.port_form = Some(AddPort {
            port,
            pin,
            name: PortText::new(name, suggested, watch),
            ty: Scalar::Text,
            refusal: None,
            default: None,
            default_refusal: None,
            default_toggle: stop(),
            default_boolean: [stop(), stop()],
            group: cx.focus_handle(),
            last_focus: focus.clone(),
            scroll: ScrollHandle::new(),
            kind_focus: stop(),
            kind_picker: None,
            apply: stop(),
            cancel: stop(),
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::studio) fn add_port_history(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.data_has_keys(window, cx) {
            return false;
        }
        let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
        else {
            return false;
        };
        let focused = |field: &PortText| field.input.focus_handle(cx).is_focused(window);
        if let Some(PortDefault::Typed(field) | PortDefault::Date(field, _, _)) = &mut form.default
            && focused(field)
        {
            field.history(redo, window, cx);
        } else if focused(&form.name) {
            form.name.history(redo, window, cx);
        }
        true
    }

    fn choose_port_default(
        &mut self,
        choice: DefaultChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme();
        let locale = self.locale;
        let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
        else {
            return;
        };
        form.default_refusal = None;
        form.default = match (choice, form.default.take()) {
            (DefaultChoice::None, _) => None,
            (DefaultChoice::Boolean(value), _) => Some(PortDefault::Boolean(value)),
            (DefaultChoice::Typed, Some(value @ PortDefault::Typed(_))) => Some(value),
            (DefaultChoice::Typed, _) if form.ty == Scalar::Integer => {
                let field = Field {
                    id: "input-default-number".into(),
                    label: say(locale, "Default value", "Giá trị mặc định").into(),
                    example: "25".into(),
                    locale,
                    disabled: false,
                    error: None,
                    earlier: Vec::new(),
                    selected: None,
                };
                let editor = cx.new(|c| {
                    FieldEditor::new(
                        field,
                        Literal::Number {
                            value: None,
                            unit: "".into(),
                        },
                        window,
                        c,
                    )
                });
                let watch = cx.observe(&editor, |s, _, c| {
                    if let Some(form) = s.data.0.as_mut().and_then(|p| p.port_form.as_mut()) {
                        form.default_refusal = None;
                    }
                    c.notify();
                });
                window.focus(&editor.read(cx).number_focus(cx), cx);
                form.scroll.scroll_to_bottom();
                Some(PortDefault::Number(editor, watch))
            }
            (DefaultChoice::Typed, _) => {
                let label = say(locale, "Default value", "Giá trị mặc định");
                let hint = match form.ty {
                    Scalar::Integer => {
                        say(locale, "A whole number, like 25", "Số nguyên, ví dụ 25")
                    }
                    Scalar::Date => "YYYY-MM-DD",
                    _ => say(locale, "Empty text", "Văn bản trống"),
                };
                let input = cx.new(|cx| {
                    let mut input = TextInput::new(theme, hint, label, cx).for_a_form(12.);
                    input.set_inline_slot(true);
                    input
                });
                let watch = TextInput::observe_committed_changes(&input, cx, |s, cx| {
                    if let Some(form) = s.data.0.as_mut().and_then(|page| page.port_form.as_mut())
                        && let Some(PortDefault::Typed(field) | PortDefault::Date(field, _, _)) =
                            &mut form.default
                    {
                        field.change(cx);
                        form.default_refusal = None;
                    }
                    cx.notify();
                });
                let field = PortText::new(input.clone(), String::new(), watch);
                if form.ty == Scalar::Date {
                    let calendar = cx.new(|c| {
                        CalendarState::new(window, c)
                            .disabled_matcher(Matcher::custom(|d| d.year() < 1))
                            .year_range((1, 10000))
                    });
                    let update = cx.subscribe_in(
                        &calendar,
                        window,
                        move |_, cal, _: &CalendarEvent, w, c| {
                            if let Some(day) = cal.read(c).date().start() {
                                input.update(c, |i, c| i.restore_value(&day.to_string(), w, c));
                                w.focus(&input.focus_handle(c), c);
                            }
                        },
                    );
                    Some(PortDefault::Date(field, calendar, update))
                } else {
                    Some(PortDefault::Typed(field))
                }
            }
        };
        if let Some(PortDefault::Typed(field) | PortDefault::Date(field, _, _)) = &form.default {
            window.focus(&field.input.focus_handle(cx), cx);
            form.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(super) fn cancel_add_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.data.0.as_mut() else {
            return;
        };
        // The first Escape closes the choices and leaves the draft in place.
        if let Some(form) = &mut page.port_form
            && form.kind_open()
        {
            self.close_port_kinds(window, cx);
        } else if let Some(form) = page.port_form.take() {
            window.focus(&page.add_ports[form.port.index()], cx);
            cx.notify();
        }
    }

    fn commit_add_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .data
            .0
            .as_ref()
            .and_then(|page| page.port_form.as_ref())
        else {
            return;
        };
        if form.kind_open() || self.blocked(cx) || form.name.input.read(cx).is_composing() {
            return;
        }
        if !form.pin.same_steps(self) {
            self.cancel_add_port(window, cx);
            self.report_stale_document_action();
            return;
        }
        let value = match &form.default {
            None => None,
            Some(PortDefault::Boolean(value)) => Some(SavedValue::Boolean(*value)),
            Some(PortDefault::Number(editor, _)) => {
                let Some(FieldDraft::Number(raw)) = editor.read(cx).draft(cx) else {
                    return;
                };
                match saved::parse_default(form.ty, &raw) {
                    Ok(v) => Some(v),
                    Err(msg) => {
                        window.focus(&editor.read(cx).number_focus(cx), cx);
                        if let Some(form) = self.data.0.as_mut().and_then(|p| p.port_form.as_mut())
                        {
                            form.default_refusal = Some(msg);
                        }
                        cx.notify();
                        return;
                    }
                }
            }
            Some(PortDefault::Typed(field) | PortDefault::Date(field, _, _)) => {
                let input = field.input.read(cx);
                if input.is_composing() {
                    return;
                }
                match saved::parse_default(form.ty, input.value()) {
                    Ok(value) => Some(value),
                    Err(error) => {
                        window.focus(&field.input.focus_handle(cx), cx);
                        if let Some(form) = self
                            .data
                            .0
                            .as_mut()
                            .and_then(|page| page.port_form.as_mut())
                        {
                            form.default_refusal = Some(error);
                        }
                        cx.notify();
                        return;
                    }
                }
            }
        };
        let name = form.name.input.read(cx).value().trim().to_owned();
        let (port, ty) = (form.port, form.ty);
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let (workflow, revision) = (draft.document().id().clone(), draft.document().revision());
        let (prefix, scope) = match port {
            Port::Input => ("input", Scope::Input),
            Port::Output => ("output", Scope::Output),
        };
        let id = draft.fresh_authored_id(prefix, revision);
        let variable = Variable {
            id: id.clone(),
            name: name.clone(),
            ty,
            scope,
        };
        let command = match port {
            Port::Input => Command::DeclareWorkflowInputWithDefault {
                workflow,
                revision,
                variable,
                value,
            },
            Port::Output => Command::DeclareWorkflowOutput {
                workflow,
                revision,
                variable,
            },
        };
        let refusal = match draft.workflow_draft_mut().dispatch_with_diagnostic(command) {
            Ok(()) => {
                if let Some(page) = &mut self.data.0 {
                    page.port_form = None;
                }
                self.set_notice(
                    match port {
                        Port::Input => Msg::VariableInputAdded,
                        Port::Output => Msg::Source(
                            "Output added · Ctrl+Z to undo",
                            "Đã thêm đầu ra · Ctrl+Z để hoàn tác",
                        ),
                    },
                    false,
                );
                self.reveal_created_data(&id, window, cx);
                if !matches!(port, Port::Input) || !SavedValue::TYPES.contains(&ty) {
                    self.show_detail(true, window, cx);
                }
                return;
            }
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) if name.is_empty() => {
                Msg::VariableNameRequired
            }
            Err(DraftEditError::Edit(EditError::InvalidVariableName)) => Msg::VariableNameUnique,
            Err(DraftEditError::WireTooLarge) => variables::TOO_LARGE,
            Err(DraftEditError::Edit(_)) => Msg::VariableFailed,
        };
        if let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
        {
            form.refusal = Some(refusal);
            window.focus(&form.name.input.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn open_port_kinds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
            .filter(|form| !form.kind_open())
        else {
            return;
        };
        let cursor = form
            .port
            .kinds()
            .iter()
            .position(|&kind| kind == form.ty)
            .unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(cursor);
        form.kind_picker = Some(KindPicker {
            cursor,
            scroll,
            search: String::new(),
            last_key: None,
            exit: None,
        });
        window.focus(&form.kind_focus, cx);
        cx.notify();
    }

    fn close_port_kinds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
        else {
            return;
        };
        let Some(picker) = form
            .kind_picker
            .as_mut()
            .filter(|picker| picker.exit.is_none())
        else {
            return;
        };
        window.focus(&form.kind_focus, cx);
        if cx.reduce_motion() {
            form.kind_picker = None;
        } else {
            // Keep the hitbox through the closing frame so clicks cannot reach the form.
            let focus = form.kind_focus.clone();
            picker.exit = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(form) = this
                        .data
                        .0
                        .as_mut()
                        .and_then(|page| page.port_form.as_mut())
                        && form.kind_focus == focus
                    {
                        form.kind_picker = None;
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }

    fn choose_port_kind(&mut self, kind: Scalar, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
            && form.kind_open()
        {
            if form.ty != kind {
                form.ty = kind;
                form.default = None;
                form.default_refusal = None;
            }
            self.close_port_kinds(window, cx);
        }
    }

    fn port_kind_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .data
            .0
            .as_mut()
            .and_then(|page| page.port_form.as_mut())
        else {
            return;
        };
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.platform || keystroke.modifiers.alt {
            return;
        }
        let key = keystroke.key.as_str();
        if matches!(key, "enter" | "space") {
            window.prevent_default();
            cx.stop_propagation();
            if !event.is_held {
                if let Some(picker) = form
                    .kind_picker
                    .as_ref()
                    .filter(|picker| picker.exit.is_none())
                {
                    let kind = form.port.kinds()[picker.cursor];
                    self.choose_port_kind(kind, window, cx);
                } else {
                    self.open_port_kinds(window, cx);
                }
            }
            return;
        }
        let Some(picker) = form
            .kind_picker
            .as_mut()
            .filter(|picker| picker.exit.is_none())
        else {
            if matches!(key, "up" | "down") {
                self.open_port_kinds(window, cx);
                cx.stop_propagation();
            }
            return;
        };
        let kinds = form.port.kinds();
        let last = kinds.len() - 1;
        let cursor = picker.cursor;
        let next = match key {
            "escape" => {
                self.close_port_kinds(window, cx);
                cx.stop_propagation();
                return;
            }
            "left" | "up" => cursor.saturating_sub(1),
            "right" | "down" => (cursor + 1).min(last),
            "home" | "pageup" => 0,
            "end" | "pagedown" => last,
            _ => {
                let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|s| s.chars().any(char::is_alphabetic))
                else {
                    return;
                };
                let now = Instant::now();
                if picker
                    .last_key
                    .is_none_or(|at| now.duration_since(at) > Duration::from_millis(700))
                {
                    picker.search.clear();
                }
                picker.last_key = Some(now);
                picker.search.push_str(&text.to_lowercase());
                (0..kinds.len())
                    .map(|offset| (cursor + offset + 1) % kinds.len())
                    .find(|&index| {
                        type_words(kinds[index], self.locale)
                            .to_lowercase()
                            .starts_with(&picker.search)
                    })
                    .unwrap_or(cursor)
            }
        };
        picker.cursor = next;
        picker.scroll.scroll_to_item(next);
        cx.notify();
        cx.stop_propagation();
    }

    pub(super) fn add_port_view(
        &self,
        form: &AddPort,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let p = Parts::new(theme, Density::Compact);
        let label = form.port.name_label(locale);
        let narrow = width < NARROW_PORT_FORM;
        let heading = match (form.port, narrow) {
            (Port::Input, true) => say(locale, "New input", "Đầu vào mới"),
            (Port::Output, true) => say(locale, "New output", "Đầu ra mới"),
            (Port::Input, false) => say(locale, "New workflow input", "Đầu vào mới của quy trình"),
            (Port::Output, false) => say(locale, "New workflow output", "Đầu ra mới của quy trình"),
        };
        let purpose = match form.port {
            Port::Input => say(
                locale,
                "Provide a value that steps can use.",
                "Cung cấp giá trị để các bước sử dụng.",
            ),
            Port::Output => say(
                locale,
                "Choose this output as the destination of a step.",
                "Chọn đầu ra này làm đích của một bước.",
            ),
        };
        let details = match form.port {
            Port::Output => purpose,
            Port::Input if form.default.is_none() => input_source(form.ty, locale),
            Port::Input => say(
                locale,
                "The default is saved in the workflow file.",
                "Giá trị mặc định được lưu trong tệp quy trình.",
            ),
        };
        let apply = p
            .button(
                "data-port-apply",
                Button::Primary,
                form.port.title(locale),
                None,
            )
            .debug_selector(|| "data-port-apply".into())
            .flex_none()
            .track_focus(&form.apply);
        let cancel = p
            .button(
                "data-port-cancel",
                Button::Quiet,
                locale.label(Msg::Cancel),
                None,
            )
            .debug_selector(|| "data-port-cancel".into())
            .flex_none()
            .track_focus(&form.cancel);
        let error = form.refusal.map(|msg| locale.label(msg));
        let kind_focus = form.kind_focus.clone();
        div()
            .id("data-port-form")
            .debug_selector(|| "data-port-form".into())
            .relative()
            .key_context("StepName")
            .track_focus(&form.group)
            .role(Role::Group)
            .aria_label(heading)
            .aria_description(details)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .on_action(cx.listener(move |s, _: &Submit, w, c| {
                if !kind_focus.is_focused(w) {
                    s.commit_add_port(w, c);
                }
            }))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| s.cancel_add_port(w, c)))
            .child(
                div()
                    .id("data-port-fields")
                    .debug_selector(|| "data-port-fields".into())
                    // Reserve room for the popup while it opens and closes.
                    .when_else(
                        form.kind_picker.is_some(),
                        |fields| fields.flex_1(),
                        |fields| fields.flex_initial(),
                    )
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&form.scroll)
                    .px(px(if narrow {
                        metrics::SPACE_8
                    } else {
                        metrics::SPACE_16
                    }))
                    .py_3()
                    .child(
                        p.fields()
                            .w_full()
                            .max_w(px(540.))
                            .when(width < 420., |fields| fields.gap_2())
                            .child(
                                div().flex().flex_col().gap_1().child(
                                    p.heading(heading)
                                        .id("data-port-heading")
                                        .debug_selector(|| "data-port-heading".into())
                                        .when(narrow, |heading| {
                                            heading
                                                .text_size(px(metrics::TITLE))
                                                .line_height(px(metrics::TITLE_LINE))
                                        })
                                        .role(Role::Heading)
                                        .aria_level(2)
                                        .aria_label(heading),
                                ),
                            )
                            .child(port_line(
                                p,
                                "data-port-name",
                                label,
                                say(locale, "Name", "Tên"),
                                form.name.input.clone(),
                            ))
                            .when_some(error, |group, message| {
                                group.child(
                                    p.note(message)
                                        .id("data-name-error")
                                        .role(Role::Alert)
                                        .aria_label(message)
                                        .text_color(rgb(theme.danger)),
                                )
                            })
                            .child(port_line(
                                p,
                                "data-port-type",
                                say(locale, "Value type", "Kiểu giá trị"),
                                say(locale, "Kind", "Kiểu"),
                                self.add_port_type_view(form, p, theme, width, cx),
                            ))
                            .when(
                                matches!(form.port, Port::Input)
                                    && !SavedValue::TYPES.contains(&form.ty),
                                |group| group.child(p.note(details)),
                            )
                            .when(
                                matches!(form.port, Port::Input)
                                    && SavedValue::TYPES.contains(&form.ty),
                                |fields| {
                                    fields.child(
                                        self.add_port_default_view(form, p, details, narrow, cx),
                                    )
                                },
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .child(in_memory_run::pressed(cancel, cx, Self::cancel_add_port))
                    .child(in_memory_run::pressed(apply, cx, Self::commit_add_port)),
            )
    }

    fn add_port_type_view(
        &self,
        form: &AddPort,
        parts: Parts,
        theme: Theme,
        width: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        const FIELD: &str = "data-port-type-select";
        let label = say(self.locale, "Value type", "Kiểu giá trị");
        let words = type_words(form.ty, self.locale);
        let narrow = width < NARROW_PORT_FORM;
        let open = form.kind_open();
        let studio = cx.entity().downgrade();
        let a11y_action = if open {
            AccessibleAction::Collapse
        } else {
            AccessibleAction::Expand
        };
        parts
            .choice_field(FIELD, label, words, open)
            .border_0()
            .relative()
            .when(narrow, |field| field.px_1().gap_1())
            .debug_selector(|| FIELD.into())
            .track_focus(&form.kind_focus)
            .when(form.kind_picker.is_none(), |field| {
                field.tooltip(commands::tip(theme, words))
            })
            .capture_key_down(cx.listener(Self::port_kind_key))
            .on_action(cx.listener(|s, _: &Tab, w, c| {
                s.close_port_kinds(w, c);
                c.propagate();
            }))
            .on_action(cx.listener(|s, _: &BackTab, w, c| {
                s.close_port_kinds(w, c);
                c.propagate();
            }))
            .on_click(cx.listener(|s, _, w, c| s.open_port_kinds(w, c)))
            .on_a11y_action(a11y_action, move |_, w, c| {
                let _ = studio.update(c, |s, c| {
                    if open {
                        s.close_port_kinds(w, c);
                    } else {
                        s.open_port_kinds(w, c);
                    }
                });
            })
            .when_some(form.kind_picker.as_ref(), |field, picker| {
                let grid = width >= 420. && form.scroll.bounds().size.height >= px(480.);
                let compact = width < 420. && !grid;
                let row_height = px(if compact { metrics::SPACE_24 } else { 36. });
                let row_inset = px(if compact {
                    metrics::SPACE_4
                } else {
                    metrics::SPACE_8
                });
                let kinds = form.port.kinds();
                let border = px(1.);
                let menu_insets = px(8.) + border * 2.;
                let desired_height = row_height
                    * kinds.len().div_ceil(if grid { 2 } else { 1 }) as f32
                    + menu_insets;
                let popup = if open {
                    parts
                        .surface("data-port-type-list", Surface::Menu, label)
                        .debug_selector(|| "dropdown-menu".into())
                        .relative()
                        .size_full()
                        .border(border)
                        .border_color(rgb(theme.border))
                        .occlude()
                        .on_mouse_down_out(cx.listener(|s, _, w, c| {
                            s.close_port_kinds(w, c);
                            c.stop_propagation();
                        }))
                        .child(
                            div()
                                .id("data-port-type-options")
                                .flex()
                                .when_else(grid, |v| v.flex_wrap(), |v| v.flex_col())
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&picker.scroll)
                                .p_1()
                                .pr_2()
                                .children(kinds.iter().enumerate().map(|(index, &kind)| {
                                    let selector = format!("data-port-kind-{index}");
                                    let words = type_words(kind, self.locale);
                                    let chosen = form.ty == kind;
                                    let current = picker.cursor == index;
                                    div()
                                        .id(selector.clone())
                                        .debug_selector(move || selector)
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .when(grid, |row| row.w(gpui::relative(0.5)).gap_1())
                                        .h(row_height)
                                        .px(row_inset)
                                        .gap(row_inset)
                                        .when(narrow, |row| row.px(px(2.)).gap(px(2.)))
                                        .rounded(px(metrics::CONTROL_RADIUS))
                                        .when_else(
                                            grid,
                                            |row| {
                                                let (icon, family) = view::type_tile(kind);
                                                row.px_1()
                                                    .gap_1()
                                                    .child(
                                                        icon.glyph(theme.tone(family).ink)
                                                            .size(px(15.))
                                                            .flex_none(),
                                                    )
                                                    .when(chosen, |row| {
                                                        row.font_weight(FontWeight::SEMIBOLD)
                                                    })
                                            },
                                            |row| row.child(library::check(theme, chosen)),
                                        )
                                        .child(div().truncate().child(
                                            if grid && kind == Scalar::Boolean {
                                                say(self.locale, "Yes / No", "Có / Không")
                                            } else {
                                                words
                                            },
                                        ))
                                        .role(Role::MenuItemRadio)
                                        .aria_label(words)
                                        .aria_toggled(toggled(chosen))
                                        .when(current, |row| {
                                            row.aria_active_descendant().bg(rgb(theme.selection))
                                        })
                                        .hover(move |style| style.bg(rgb(theme.hover)))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |s, _, w, c| {
                                            s.choose_port_kind(kind, w, c)
                                        }))
                                })),
                        )
                } else {
                    div().id("data-port-type-exit").size_full().occlude()
                };
                let fields = form.scroll.clone();
                let options = picker.scroll.clone();
                let cursor = picker.cursor;
                field.child(
                    gpui::canvas(
                        move |inner, window, cx| {
                            let anchor = inner;
                            // The tracked fields exclude the fixed footer and have been measured
                            // by the parent scroll container before prepainting the trigger.
                            let fields = fields.bounds();
                            let gap = px(8.);
                            let margin = px(4.);
                            let lower = anchor.bottom().max(fields.top()) + gap;
                            let upper = anchor.top().min(fields.bottom()) - gap;
                            let below = (fields.bottom() - margin - lower).max(px(0.));
                            let above = (upper - fields.top() - margin).max(px(0.));
                            let opens_below = below >= desired_height || below >= above;
                            let height =
                                desired_height.min(if opens_below { below } else { above });
                            let y = if opens_below { lower } else { upper - height };
                            let previous = options.bounds().size;
                            let viewport =
                                size(anchor.size.width - border * 2., height - border * 2.);
                            if open
                                && ((viewport.height - previous.height).abs() >= px(1.)
                                    || (viewport.width - previous.width).abs() >= px(1.))
                            {
                                // Keep keyboard focus in view when the viewport resizes.
                                options.scroll_to_item(cursor);
                            }
                            let mut popup = popup
                                .when(open && height < desired_height, |popup| {
                                    popup.child(
                                        div()
                                            .absolute()
                                            .right_0()
                                            .top_1()
                                            .bottom_1()
                                            .w(px(crate::ui::SCROLLBAR_GUTTER))
                                            .on_mouse_down(MouseButton::Left, |_, w, _| {
                                                w.prevent_default();
                                            })
                                            .child(crate::ui::scrollbar(
                                                "data-port-type-scrollbar",
                                                gpui_component::scroll::ScrollbarAxis::Vertical,
                                                &options,
                                            )),
                                    )
                                })
                                .into_any_element();
                            popup.layout_as_root(
                                size(anchor.size.width, height).into(),
                                window,
                                cx,
                            );
                            window.defer_draw(
                                popup,
                                point(anchor.left(), y),
                                0,
                                Some(ContentMask { bounds: fields }),
                            );
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }

    fn add_port_default_view(
        &self,
        form: &AddPort,
        parts: Parts,
        details: &'static str,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let label = say(locale, "Default value", "Giá trị mặc định");
        let setting = form.default.is_none();
        let toggle_label = if setting {
            say(locale, "Asks at Run", "Hỏi khi chạy")
        } else {
            say(locale, "Clear", "Xóa")
        };
        let toggle = parts
            .button("data-port-default-set", Button::Quiet, toggle_label, None)
            .justify_start()
            .px(px(if narrow { 4. } else { 8. }))
            .aria_label(if setting {
                say(locale, "Set default for input", "Đặt mặc định cho đầu vào")
            } else {
                say(locale, "Clear default", "Xóa mặc định")
            })
            .aria_description(toggle_label)
            .debug_selector(|| "data-port-default-set".into())
            .track_focus(&form.default_toggle);
        let choice = if form.default.is_some() {
            DefaultChoice::None
        } else if form.ty == Scalar::Boolean {
            DefaultChoice::Boolean(false)
        } else {
            DefaultChoice::Typed
        };
        let toggle = in_memory_run::pressed(toggle, cx, move |s, w, c| {
            s.choose_port_default(choice, w, c)
        });
        let start = say(locale, "Start value", "Giá trị đầu");
        let line =
            |input: AnyElement| port_line(parts, "data-port-default-value", label, start, input);
        let editor = match &form.default {
            None => {
                return div().w_full().child(port_line(
                    parts,
                    "data-port-start",
                    label,
                    start,
                    toggle,
                ));
            }
            Some(PortDefault::Number(editor, _watch)) => line(
                div()
                    .max_w(px(120.))
                    .child(editor.clone())
                    .into_any_element(),
            )
            // A spin button can only expose a numeric value. Keep
            // incomplete text available to assistive technology.
            .when_some(editor.read(cx).draft(cx), |group, draft| {
                if let FieldDraft::Number(raw) = draft
                    && !raw.is_empty()
                    && raw.parse::<i64>().is_err()
                {
                    group.aria_label(format!("{label} · {raw}"))
                } else {
                    group
                }
            }),
            Some(PortDefault::Date(field, calendar, _watch)) => {
                let calendar = calendar.clone();
                let button = KitButton::new("data-calendar")
                    .ghost()
                    .small()
                    .accessibility_label(say(locale, "Choose a date", "Chọn ngày"))
                    .child(Icon::Calendar.glyph(self.theme().ink));
                let popover = Popover::new("data-days")
                    .track_focus(&calendar.read(cx).focus_handle)
                    .trigger(button)
                    .content(move |_, _, _| Calendar::new(&calendar).border_0().p_0());
                line(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .relative()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .child(field.input.clone())
                                .when(field.input.read(cx).value().is_empty(), |slot| {
                                    slot.child(
                                        parts
                                            .caption("YYYY-MM-DD")
                                            .absolute()
                                            .left_0()
                                            .debug_selector(|| "data-date-hint".into()),
                                    )
                                }),
                        )
                        .child(popover)
                        .into_any_element(),
                )
                .aria_description("YYYY-MM-DD")
            }
            Some(PortDefault::Typed(field)) => line(field.input.clone().into_any_element()),
            Some(PortDefault::Boolean(value)) => {
                let choices = [
                    (true, "data-port-default-yes", say(locale, "Yes", "Có")),
                    (false, "data-port-default-no", say(locale, "No", "Không")),
                ]
                .into_iter()
                .zip(&form.default_boolean)
                .map(|((choice, id, words), focus)| {
                    let button = parts
                        .segment(id, words, choice == *value)
                        .debug_selector(move || id.into())
                        .track_focus(focus);
                    in_memory_run::pressed(button, cx, move |s, w, c| {
                        s.choose_port_default(DefaultChoice::Boolean(choice), w, c);
                    })
                });
                port_line(
                    parts,
                    "data-port-default-boolean",
                    label,
                    start,
                    parts
                        .segments("data-port-default-choices", label)
                        .flex_wrap()
                        .children(choices),
                )
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(editor)
            .when_some(form.default_refusal, |group, msg| {
                group.child(
                    parts
                        .note(locale.label(msg))
                        .id("data-default-error")
                        .role(Role::Alert)
                        .aria_label(locale.label(msg))
                        .text_color(rgb(self.theme().danger)),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(toggle.aria_description(details)),
            )
    }

    pub(super) fn delete_port_button(
        &self,
        page: &Page,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let port = Port::of(variable.scope)?;
        let label = match port {
            Port::Input => say(self.locale, "Delete input…", "Xóa đầu vào…"),
            Port::Output => say(self.locale, "Remove output…", "Bỏ đầu ra…"),
        };
        let id = variable.id.clone();
        let button = Parts::new(theme, Density::Compact)
            .button("data-delete-port", Button::Quiet, label, None)
            .debug_selector(|| "data-delete-port".into())
            .flex_none()
            .track_focus(&page.delete_port);
        Some(in_memory_run::pressed(button, cx, move |s, w, c| {
            s.confirm_remove_port(&id, w, c)
        }))
    }

    fn confirm_remove_port(&mut self, id: &Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx) || self.saved_value_holds(window, cx) {
            return;
        }
        let (Some(pin), Some(draft)) = (DraftPin::current(self), self.document.editable()) else {
            return;
        };
        let document = draft.document();
        let Some(variable) = document
            .variables()
            .iter()
            .find(|variable| &variable.id == id)
        else {
            return;
        };
        let locale = self.locale;
        let workflow = document.id().clone();
        let revision = document.revision();
        let (question, command, verb) = match variable.scope {
            Scope::Input => (
                say(locale, "Delete input", "Xóa đầu vào"),
                Command::RemoveWorkflowInput {
                    workflow,
                    revision,
                    variable: id.clone(),
                },
                say(locale, "Delete", "Xóa"),
            ),
            Scope::Output => (
                say(locale, "Remove output", "Bỏ đầu ra"),
                Command::RemoveWorkflowOutput {
                    workflow,
                    revision,
                    variable: id.clone(),
                },
                say(locale, "Remove", "Bỏ"),
            ),
            Scope::Local => return,
        };
        let usages = (variable.scope == Scope::Output).then(|| uses(document));
        let output = usages.as_ref().and_then(|items| items.get(id));
        let input = document.input_used_by(id);
        let readers = output.map(|u| u.readers.as_slice()).unwrap_or_default();
        let writers = output.map(|u| u.writers.as_slice()).unwrap_or_default();
        let count = input.as_ref().map_or(readers.len(), Vec::len);
        let steps = |nodes: &[&Node], total: usize| {
            let mut titles = nodes
                .iter()
                .take(4)
                .map(|node| {
                    let number = Self::step_number(draft, node.id()).unwrap_or_default();
                    format!("#{number} {}", draft.localized_title(node, locale))
                })
                .collect::<Vec<_>>();
            if total > titles.len() {
                titles.push(format!("+{}", total - titles.len()));
            }
            titles.join(" · ")
        };
        let input_steps = input.map(|ids| {
            ids.into_iter()
                .take(4)
                .filter_map(|id| draft.node(id))
                .collect::<Vec<_>>()
        });
        let mut detail = if count == 0 {
            say(locale, "No step uses it.", "Chưa có bước nào dùng.").to_owned()
        } else {
            format!(
                "{}\n{}",
                say(locale, "Used by", "Được dùng bởi"),
                steps(input_steps.as_deref().unwrap_or(readers), count)
            )
        };
        let refused = match draft.workflow_draft().would_take(command.clone()) {
            Err(DraftEditError::Edit(EditError::InvalidBinding)) => Some(say(
                locale,
                "Remove the references from those steps before deleting this item.",
                "Hãy bỏ tham chiếu khỏi các bước đó trước khi xóa mục này.",
            )),
            Err(_) => Some(locale.label(Msg::VariableFailed)),
            Ok(()) => None,
        };
        if !writers.is_empty() {
            detail.push_str(&format!(
                "\n\n{}\n{}\n{}",
                say(locale, "Filled by", "Được ghi bởi"),
                steps(writers, writers.len()),
                say(
                    locale,
                    "The value stays in Data and the steps keep using it.",
                    "Giá trị vẫn nằm trong Dữ liệu và các bước vẫn dùng được."
                ),
            ));
        }
        let mut buttons = vec![PromptButton::cancel(locale.label(Msg::Cancel))];
        if let Some(reason) = refused {
            detail.push_str("\n\n");
            detail.push_str(reason);
        } else {
            buttons.push(PromptButton::new(verb));
        }
        let title = format!("{question} “{}”?", variable.name);
        self.file_busy = true;
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&detail), &buttons, cx);
        cx.spawn_in(window, async move |studio, cx| {
            let choice = answer.await.ok();
            studio
                .update_in(cx, |s, w, c| {
                    s.file_busy = false;
                    if choice == Some(1) && refused.is_none() {
                        if !pin.same_steps(s) || !s.data_open() {
                            s.report_stale_document_action();
                        } else if let Some(draft) = s.document.editable_mut() {
                            let result =
                                draft.workflow_draft_mut().dispatch_with_diagnostic(command);
                            match result {
                                Ok(()) => {
                                    s.set_notice(
                                        Msg::Source(
                                            "Removed · Ctrl+Z to undo",
                                            "Đã bỏ · Ctrl+Z để hoàn tác",
                                        ),
                                        false,
                                    );
                                    s.fill_data(w, c);
                                }
                                Err(DraftEditError::WireTooLarge) => {
                                    s.set_notice(variables::TOO_LARGE, true)
                                }
                                Err(_) => s.set_notice(Msg::VariableFailed, true),
                            }
                        }
                    }
                    s.data_takes_keys(w, c);
                    c.notify();
                })
                .ok();
        })
        .detach();
    }
}
