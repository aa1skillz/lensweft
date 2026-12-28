//! Typed Input and Output operations on the current Data draft.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use gpui::{PromptButton, PromptLevel};
use herogpui_components::{Dropdown, DropdownPlacement, MenuItem, SelectionMode, extend};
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
    default_toggle: FocusHandle,
    default_boolean: [FocusHandle; 2],
    group: FocusHandle,
    last_focus: FocusHandle,
    scroll: ScrollHandle,
    kind_focus: FocusHandle,
    kind_open: bool,
    apply: FocusHandle,
    cancel: FocusHandle,
}

impl AddPort {
    pub(super) fn remember_focus(&mut self, window: &Window, cx: &App) {
        if self.kind_open {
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
    #[cfg(test)]
    pub(in crate::studio) fn add_port_type_test_state(&self) -> (Scalar, bool, bool) {
        let form = self
            .data
            .0
            .as_ref()
            .and_then(|page| page.port_form.as_ref())
            .expect("the Data port form should be open");
        (form.ty, form.kind_open, form.default.is_some())
    }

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
            default_toggle: stop(),
            default_boolean: [stop(), stop()],
            group: cx.focus_handle(),
            last_focus: focus.clone(),
            scroll: ScrollHandle::new(),
            kind_focus: stop(),
            kind_open: false,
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
        let Some(page) = self.data.0.as_mut() else {
            return;
        };
        // Studio's Escape binding can dispatch before the Hero menu sees the
        // raw key. Close the active choice first and leave the draft in place.
        if let Some(form) = &mut page.port_form
            && form.kind_open
        {
            form.kind_open = false;
            window.focus(&form.kind_focus, cx);
            cx.notify();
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
        if form.kind_open || self.blocked(cx) || form.name.input.read(cx).is_composing() {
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
            // Parts uses GPUI's focus state. The floating Hero menu has a
            // separate modality flag for the row under the keyboard cursor.
            .capture_any_mouse_down(|_, _, cx| extend::set_focus_visible(false, cx))
            .capture_key_down(|event, _, cx| {
                if matches!(
                    event.keystroke.key.as_str(),
                    "enter" | "space" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
                ) {
                    extend::set_focus_visible(true, cx);
                }
            })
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
                                    .debug_selector(|| "data-port-name".into()),
                            )
                            .child(
                                p.field_group(
                                    "data-port-type",
                                    say(locale, "Value type", "Kiểu giá trị"),
                                    self.add_port_type_view(form, p, theme, cx),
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
            .when(form.kind_open, |form| {
                // Hero draws its menu above this hitbox. Keep the form underneath
                // from handling the same mouse press as a menu row.
                form.child(div().absolute().inset_0().occlude())
            })
    }

    fn add_port_type_view(
        &self,
        form: &AddPort,
        parts: Parts,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Dropdown {
        const FIELD: &str = "data-port-type-select";
        let locale = self.locale;
        let label = say(locale, "Value type", "Kiểu giá trị");
        let words = type_words(form.ty, locale);
        let focus = form.kind_focus.clone();
        let opened_focus = focus.clone();
        let trigger = parts
            .choice_field(FIELD, label, words, form.kind_open)
            .debug_selector(|| FIELD.into())
            .track_focus(&focus)
            .when(!form.kind_open, |field| {
                field.tooltip(commands::tip(theme, words))
            })
            .on_click(|_, _, _| {});
        let kinds = form.port.kinds();
        let selected = kinds.iter().position(|&kind| kind == form.ty);
        let items = kinds
            .iter()
            .enumerate()
            .map(|(index, &kind)| MenuItem::new(index.to_string(), type_words(kind, locale)))
            .collect();
        let studio = cx.entity().downgrade();
        let opened = studio.clone();
        Dropdown::new("data-port-type-list", trigger, items, form.kind_open)
            .placement(DropdownPlacement::BottomStart)
            .selection_mode(SelectionMode::Single)
            .indicator_content(move |_, on, _| library::check(theme, on))
            .selected_keys(selected.map(|index| index.to_string()))
            .item_content(move |key, _| {
                let index = key.parse::<usize>().expect("Data type keys are indices");
                div()
                    .debug_selector(move || format!("data-port-kind-{index}"))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(type_words(kinds[index], locale))
                    .into_any_element()
            })
            .on_open_change(move |&open, window, cx| {
                let _ = opened.update(cx, |studio, cx| {
                    if let Some(form) = studio
                        .data
                        .0
                        .as_mut()
                        .and_then(|page| page.port_form.as_mut())
                        && form.kind_focus == opened_focus
                    {
                        form.kind_open = open;
                        cx.notify();
                    }
                });
                if !open {
                    let (studio, focus) = (opened.clone(), opened_focus.clone());
                    // Hero gives the keys back to the wrapper; restore the
                    // actual tab stop after the dropdown has closed.
                    window.defer(cx, move |window, cx| {
                        let Some(studio) = studio.upgrade() else {
                            return;
                        };
                        let form = studio
                            .read(cx)
                            .data
                            .0
                            .as_ref()
                            .and_then(|page| page.port_form.as_ref());
                        if form.is_some_and(|form| {
                            form.kind_focus == focus
                                && !form.kind_open
                                && form.group.contains_focused(window, cx)
                        }) {
                            window.focus(&focus, cx);
                        }
                    });
                }
            })
            .on_action(move |key, window, cx| {
                let Some(&kind) = key.parse::<usize>().ok().and_then(|index| kinds.get(index))
                else {
                    return;
                };
                let (studio, focus) = (studio.clone(), focus.clone());
                window.defer(cx, move |window, cx| {
                    let _ = studio.update(cx, |studio, cx| {
                        if let Some(form) = studio
                            .data
                            .0
                            .as_mut()
                            .and_then(|page| page.port_form.as_mut())
                            && form.kind_focus == focus
                        {
                            form.kind_open = false;
                            if form.ty != kind {
                                form.ty = kind;
                                form.default = None;
                                form.default_refusal = None;
                            }
                            window.focus(&focus, cx);
                            cx.notify();
                        }
                    });
                });
            })
            .sx(|shell| shell.w_full().items_stretch())
    }

    fn add_port_default_view(
        &self,
        form: &AddPort,
        parts: Parts,
        details: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let label = say(locale, "Default value", "Giá trị mặc định");
        let toggle = parts
            .check(
                "data-port-default-set",
                say(locale, "Set a default", "Đặt giá trị mặc định"),
                form.default.is_some(),
            )
            .debug_selector(|| "data-port-default-set".into())
            .track_focus(&form.default_toggle);
        let choice = if form.default.is_some() {
            DefaultChoice::None
        } else if form.ty == Scalar::Boolean {
            DefaultChoice::Boolean(false)
        } else {
            DefaultChoice::Typed
        };
        let state = form
            .default_refusal
            .map_or(State::Rest, |msg| State::Error(locale.label(msg)));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(in_memory_run::pressed(toggle, cx, move |s, w, c| {
                s.choose_port_default(choice, w, c);
            }))
            .map(|fields| match &form.default {
                Some(PortDefault::Typed(field)) => fields.child(
                    parts
                        .state(state)
                        .field_group(
                            "data-port-default-value",
                            label,
                            field.input.clone(),
                            Some(details.into()),
                        )
                        .w_full()
                        .debug_selector(|| "data-port-default-value".into()),
                ),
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
                    fields.child(
                        parts.field_group(
                            "data-port-default-boolean",
                            label,
                            parts
                                .segments("data-port-default-choices", label)
                                .flex_wrap()
                                .children(choices),
                            Some(details.into()),
                        ),
                    )
                }
                None => fields.child(parts.note(details)),
            })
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
