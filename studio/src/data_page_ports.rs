//! Typed Input and Output operations on the current Data draft.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use gpui::{IndentAdjustment, LineFragment, PromptButton, PromptLevel};
use lensweft_editor::workflow::DraftEditError;
use lensweft_editor::{Command, EditError, SavedValue, WORKFLOW_INPUT_TYPES};
use std::collections::VecDeque;
use view::say;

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
    default_choices: [FocusHandle; 3],
    group: FocusHandle,
    last_focus: FocusHandle,
    scroll: ScrollHandle,
    kinds: Vec<FocusHandle>,
    apply: FocusHandle,
    cancel: FocusHandle,
}

impl AddPort {
    pub(super) fn remember_focus(&mut self, window: &Window, cx: &App) {
        if self.group.contains_focused(window, cx)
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
        if let Some(PortDefault::Typed(field)) = &self.default
            && self.last_focus == field.input.focus_handle(cx)
        {
            self.scroll.scroll_to_bottom();
        }
    }
}

enum PortDefault {
    Boolean(bool),
    Typed(PortText),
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
    pub(super) fn add_port_button(
        &self,
        page: &Page,
        port: Port,
        compact: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = match port {
            Port::Input => "data-add-input",
            Port::Output => "data-add-output",
        };
        let label = port.title(self.locale);
        let button = Parts::new(theme, Density::Compact)
            .button(
                id,
                if compact {
                    Button::Quiet
                } else {
                    Button::Secondary
                },
                label,
                Some(Icon::Plus),
            )
            .aria_label(label)
            .aria_description(port.purpose(self.locale))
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
            TextInput::single_line(theme, "", label, cx)
                .with_offered_value(&suggested)
                .for_a_form(12.)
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
            default_choices: [stop(), stop(), stop()],
            group: cx.focus_handle(),
            last_focus: focus.clone(),
            scroll: ScrollHandle::new(),
            kinds: port.kinds().iter().map(|_| stop()).collect(),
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
        if !self.results_have_keys(window, cx) {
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
        if let Some(PortDefault::Typed(field)) = &mut form.default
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
            (DefaultChoice::Typed, _) => {
                let label = say(locale, "Default value", "Giá trị mặc định");
                let hint = match form.ty {
                    Scalar::Integer => {
                        say(locale, "A whole number, like 25", "Số nguyên, ví dụ 25")
                    }
                    Scalar::Date => "YYYY-MM-DD",
                    _ => say(locale, "Empty text", "Văn bản trống"),
                };
                let input = cx.new(|cx| TextInput::new(theme, hint, label, cx).for_a_form(12.));
                let watch = TextInput::observe_committed_changes(&input, cx, |s, cx| {
                    if let Some(form) = s.data.0.as_mut().and_then(|page| page.port_form.as_mut())
                        && let Some(PortDefault::Typed(field)) = &mut form.default
                    {
                        field.change(cx);
                        form.default_refusal = None;
                    }
                    cx.notify();
                });
                Some(PortDefault::Typed(PortText::new(
                    input,
                    String::new(),
                    watch,
                )))
            }
        };
        if let Some(PortDefault::Typed(field)) = &form.default {
            window.focus(&field.input.focus_handle(cx), cx);
            form.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(super) fn cancel_add_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.data.0
            && let Some(form) = page.port_form.take()
        {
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
        if self.blocked(cx) || form.name.input.read(cx).is_composing() {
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
            Some(PortDefault::Typed(field)) => {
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
        let heading = match form.port {
            Port::Input => say(locale, "New workflow input", "Đầu vào mới của quy trình"),
            Port::Output => say(locale, "New workflow output", "Đầu ra mới của quy trình"),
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
        let name = form.name.input.read(cx).value();
        let scale = cx.text_scale_factor().clamp(1., 2.25);
        let field_width = (width - 32.).min(540.);
        // The entry keeps its single-line keyboard behavior. When the caret
        // scrolls the field, the full name is still readable beneath it.
        let show_full_name = cx
            .text_system()
            .line_wrapper(gpui::font(adaptive::FAMILY), px(metrics::BODY * scale))
            .wrap_line(
                &[LineFragment::Text { text: name }],
                px((field_width - 28.).max(1.)),
                IndentAdjustment::NoIndent,
            )
            .next()
            .is_some();
        let choices =
            form.port
                .kinds()
                .iter()
                .zip(&form.kinds)
                .enumerate()
                .map(|(index, (&kind, focus))| {
                    let choice = p
                        .segment(
                            ("data-port-kind", index),
                            type_words(kind, locale),
                            kind == form.ty,
                        )
                        .debug_selector(move || format!("data-port-kind-{index}"))
                        .flex_none()
                        .track_focus(focus);
                    in_memory_run::pressed(choice, cx, move |s, _, c| {
                        if let Some(form) =
                            s.data.0.as_mut().and_then(|page| page.port_form.as_mut())
                            && form.ty != kind
                        {
                            form.ty = kind;
                            form.default = None;
                            form.default_refusal = None;
                            c.notify();
                        }
                    })
                });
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
                Button::Secondary,
                locale.label(Msg::Cancel),
                None,
            )
            .debug_selector(|| "data-port-cancel".into())
            .flex_none()
            .track_focus(&form.cancel);
        let error = form.refusal.map(|msg| locale.label(msg));
        div()
            .id("data-port-form")
            .debug_selector(|| "data-port-form".into())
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
            .on_action(cx.listener(|s, _: &Submit, w, c| s.commit_add_port(w, c)))
            .on_action(cx.listener(|s, _: &Dismiss, w, c| s.cancel_add_port(w, c)))
            .child(
                div()
                    .id("data-port-fields")
                    .debug_selector(|| "data-port-fields".into())
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&form.scroll)
                    .px_4()
                    .py_3()
                    .child(
                        p.fields()
                            .w_full()
                            .max_w(px(540.))
                            .when(width < 420., |fields| fields.gap_2())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        p.heading(heading)
                                            .id("data-port-heading")
                                            .debug_selector(|| "data-port-heading".into())
                                            .role(Role::Heading)
                                            .aria_level(2)
                                            .aria_label(heading),
                                    )
                                    .child(p.note(purpose)),
                            )
                            .child(
                                p.state(error.map_or(State::Rest, State::Error))
                                    .field_group(
                                        "data-port-name",
                                        label,
                                        form.name.input.clone(),
                                        None,
                                    )
                                    .debug_selector(|| "data-port-name".into())
                                    .when(show_full_name, |field| {
                                        field.child(
                                            p.note(name.to_owned())
                                                .id("data-port-full-name")
                                                .debug_selector(|| "data-port-full-name".into()),
                                        )
                                    }),
                            )
                            .child(
                                p.field_group(
                                    "data-port-type",
                                    say(locale, "Value type", "Kiểu giá trị"),
                                    p.segments(
                                        "data-port-types",
                                        say(locale, "Value type", "Kiểu giá trị"),
                                    )
                                    .flex_wrap()
                                    .children(choices),
                                    (matches!(form.port, Port::Input)
                                        && !SavedValue::TYPES.contains(&form.ty))
                                    .then(|| details.into()),
                                ),
                            )
                            .when(
                                matches!(form.port, Port::Input)
                                    && SavedValue::TYPES.contains(&form.ty),
                                |fields| {
                                    fields.child(self.add_port_default_view(form, p, details, cx))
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
                    .border_t_1()
                    .border_color(rgb(theme.border))
                    .px_4()
                    .py_2()
                    .child(in_memory_run::pressed(apply, cx, Self::commit_add_port))
                    .child(in_memory_run::pressed(cancel, cx, Self::cancel_add_port)),
            )
    }

    fn add_port_default_view(
        &self,
        form: &AddPort,
        parts: Parts,
        details: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let label = say(locale, "Default value", "Giá trị mặc định");
        let none = (
            DefaultChoice::None,
            "data-port-default-none",
            say(locale, "No default", "Không đặt"),
        );
        let choices = if form.ty == Scalar::Boolean {
            [
                Some(none),
                Some((
                    DefaultChoice::Boolean(true),
                    "data-port-default-yes",
                    say(locale, "Yes", "Có"),
                )),
                Some((
                    DefaultChoice::Boolean(false),
                    "data-port-default-no",
                    say(locale, "No", "Không"),
                )),
            ]
        } else {
            [
                Some(none),
                Some((
                    DefaultChoice::Typed,
                    "data-port-default-set",
                    say(locale, "Set default", "Đặt mặc định"),
                )),
                None,
            ]
        };
        let choices =
            choices
                .into_iter()
                .zip(&form.default_choices)
                .filter_map(|(choice, focus)| {
                    let (choice, id, words) = choice?;
                    let active = match (choice, &form.default) {
                        (DefaultChoice::None, None)
                        | (DefaultChoice::Typed, Some(PortDefault::Typed(_))) => true,
                        (DefaultChoice::Boolean(choice), Some(PortDefault::Boolean(value))) => {
                            choice == *value
                        }
                        _ => false,
                    };
                    let button = parts
                        .segment(id, words, active)
                        .debug_selector(move || id.into())
                        .flex_none()
                        .track_focus(focus);
                    Some(in_memory_run::pressed(button, cx, move |s, w, c| {
                        s.choose_port_default(choice, w, c)
                    }))
                });
        let field = match &form.default {
            Some(PortDefault::Typed(field)) => Some(
                div()
                    .debug_selector(|| "data-port-default-value".into())
                    .child(field.input.clone()),
            ),
            _ => None,
        };
        let state = form
            .default_refusal
            .map_or(State::Rest, |msg| State::Error(locale.label(msg)));
        parts.state(state).field_group(
            "data-port-default",
            label,
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    parts
                        .segments("data-port-default-choices", label)
                        .flex_wrap()
                        .children(choices),
                )
                .children(field),
            Some(details.into()),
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
