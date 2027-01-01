//! Edit the arguments of a saved Call as one Editor transaction.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{Date, Input, MessagePart, Scalar};
use std::collections::{BTreeMap, HashMap};

pub(super) const TITLE: Msg = Msg::Source("Edit subflow inputs", "Sửa đầu vào quy trình con");
const FIXED: Msg = Msg::Source("Fixed value", "Giá trị cố định");
const VARIABLE: Msg = Msg::Source("Choose variable", "Chọn biến");
const UNSET: Msg = Msg::Source("No value", "Chưa có giá trị");
const COMPOSE: Msg = Msg::Source("Compose text", "Soạn văn bản");
const ENTER_TEXT: Msg = Msg::Source("Enter text", "Nhập văn bản");

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Unset,
    Fixed,
    Variable(Id),
}

#[derive(Clone)]
enum Edit {
    Source(Source),
    ChooseVariable,
    PickVariable(usize),
    Boolean(bool),
}

struct VariablePicker {
    port: usize,
    controls: Vec<FocusHandle>,
    scroll: ScrollHandle,
}

struct Port {
    id: Id,
    name: String,
    ty: Scalar,
    original: Option<Input>,
    source: Source,
    unset: FocusHandle,
    fixed: FocusHandle,
    choose: FocusHandle,
    text: Option<log_parts::Editor>,
    boolean: bool,
    boolean_focus: [FocusHandle; 2],
    field: Option<Entity<TextInput>>,
    choices: Rc<[Id]>,
}

impl Port {
    fn controls(&self, picker: Option<&VariablePicker>, cx: &App) -> Vec<FocusHandle> {
        let mut controls = vec![self.unset.clone()];
        if supports_fixed(self.ty) {
            controls.push(self.fixed.clone());
        }
        if !self.choices.is_empty() {
            controls.push(self.choose.clone());
        }
        if let Some(picker) = picker {
            controls.extend(picker.controls.iter().cloned());
        }
        if self.source == Source::Fixed {
            if self.ty == Scalar::Boolean {
                controls.extend(self.boolean_focus.iter().cloned());
            } else if let Some(field) = &self.field {
                if let Some(text) = &self.text {
                    controls.extend(text.field_order(field, cx));
                } else {
                    controls.push(field.focus_handle(cx));
                }
            }
        }
        controls
    }

    fn value(&self, cx: &App) -> Result<Option<Input>, Msg> {
        match &self.source {
            Source::Unset => Ok(None),
            Source::Variable(id) => Ok(Some(Input::Variable(id.clone()))),
            Source::Fixed if self.ty == Scalar::Boolean => Ok(Some(Input::Boolean(self.boolean))),
            Source::Fixed => {
                let value = self.field.as_ref().ok_or(Msg::FormStale)?.read(cx).value();
                if let Some(text) = &self.text {
                    let parts = text.parts(value);
                    if let Some(Input::TextParts(original)) = &self.original
                        && log_parts::normalized(original) == parts
                    {
                        return Ok(self.original.clone());
                    }
                    if parts.iter().any(|part| part.reference().is_some()) {
                        return Ok(Some(Input::TextParts(parts)));
                    }
                }
                parse_fixed(self.ty, value).map(Some)
            }
        }
    }
}

fn supports_fixed(ty: Scalar) -> bool {
    matches!(
        ty,
        Scalar::Boolean
            | Scalar::Integer
            | Scalar::Text
            | Scalar::Date
            | Scalar::FilePath
            | Scalar::FolderPath
    )
}

fn parse_fixed(ty: Scalar, text: &str) -> Result<Input, Msg> {
    let invalid = |en, vi| Msg::Source(en, vi);
    match ty {
        Scalar::Text => Ok(Input::Text(text.into())),
        Scalar::Integer => text.trim().parse::<i64>().map(Input::Integer).map_err(|_| {
            invalid(
                "Enter a whole number in the Integer range.",
                "Nhập số nguyên trong phạm vi Integer.",
            )
        }),
        Scalar::Date => Date::from_wire(text).map(Input::Date).ok_or_else(|| {
            invalid(
                "Enter a date as YYYY-MM-DD.",
                "Nhập ngày theo định dạng YYYY-MM-DD.",
            )
        }),
        Scalar::FilePath | Scalar::FolderPath if text.trim().is_empty() => {
            Err(invalid("Enter a path.", "Nhập đường dẫn."))
        }
        Scalar::FilePath => Ok(Input::FilePath(text.into())),
        Scalar::FolderPath => Ok(Input::FolderPath(text.into())),
        _ => Err(Msg::BindingUnavailable),
    }
}

pub(super) struct CallForm {
    pin: DraftPin,
    target: BindingTarget,
    title: String,
    ports: Vec<Port>,
    variable_labels: HashMap<Id, String>,
    variable_picker: Option<VariablePicker>,
    text_picker_port: Option<usize>,
    text_labels: HashMap<Id, (Scalar, String)>,
    empty: FocusHandle,
    scroll: ScrollHandle,
}

impl CallForm {
    pub(super) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub(super) fn answers(&self, cx: &App) -> Vec<String> {
        let said = |port: &Port| {
            let source = match &port.source {
                Source::Unset => "-".to_owned(),
                Source::Fixed => "=".to_owned(),
                Source::Variable(id) => id.as_str().to_owned(),
            };
            let words = port.field.as_ref().map(|field| field.read(cx).value());
            let text = port.text.as_ref().map(|text| text.words());
            format!("{source} {words:?} {text:?} {}", port.boolean)
        };
        self.ports.iter().map(said).collect()
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    fn new(
        draft: &Draft,
        pin: DraftPin,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) -> Result<Self, Msg> {
        let Some(Node::Call {
            id,
            subflow,
            inputs,
            ..
        }) = draft.selected_node()
        else {
            return Err(Msg::FormStale);
        };
        let document = draft.document();
        let signature = document
            .callable()
            .iter()
            .find(|signature| signature.id() == subflow)
            .ok_or(Msg::FormStale)?;
        let callee = document.subflow(subflow);
        let sources = draft
            .editor()
            .saved_call_sources(document.id(), document.revision(), id)
            .map_err(|_| Msg::BindingUnavailable)?;
        let names = file_form::name_counts(document.variables());
        let variable_labels = document
            .variables()
            .iter()
            .map(|var| (var.id.clone(), file_form::variable_label(var, &names)))
            .collect();
        let mut grouped: Vec<(Scalar, Vec<Id>)> = Vec::new();
        for source in sources {
            if let Some((_, choices)) = grouped.iter_mut().find(|(ty, _)| *ty == source.ty) {
                choices.push(source.id.clone());
            } else {
                grouped.push((source.ty, vec![source.id.clone()]));
            }
        }
        let grouped: Vec<(Scalar, Rc<[Id]>)> = grouped
            .into_iter()
            .map(|(ty, choices)| (ty, choices.into()))
            .collect();
        let empty_choices = Rc::from([]);
        let mut port_names = HashMap::new();
        for port in signature.inputs() {
            *port_names.entry(port.name.as_str()).or_insert(0usize) += 1;
        }
        let mut ports = Vec::new();
        let has_text = signature
            .inputs()
            .iter()
            .any(|port| port.ty == Scalar::Text);
        let text_labels: HashMap<_, _> = if has_text {
            document
                .variables()
                .iter()
                .map(|var| {
                    (
                        var.id.clone(),
                        (
                            var.ty,
                            log_parts::source_label(var, names[var.name.as_str()] > 1, locale),
                        ),
                    )
                })
                .collect()
        } else {
            HashMap::new()
        };
        let mixed_choices: Rc<[_]> = if has_text {
            draft
                .editor()
                .saved_call_text_piece_sources(document.id(), document.revision(), id)
                .map_err(|_| Msg::BindingUnavailable)?
                .into_iter()
                .filter_map(|source| {
                    Some((
                        log_parts::source_part(source)?,
                        text_labels[&source.id].1.clone(),
                    ))
                })
                .collect()
        } else {
            Rc::from([])
        };
        for port in signature.inputs() {
            let name = if port.name.trim().is_empty() {
                port.id.as_str().to_owned()
            } else if port_names[port.name.as_str()] > 1 {
                format!("{} · {}", port.name, port.id.as_str())
            } else {
                port.name.clone()
            };
            let original = inputs.get(&port.id).cloned();
            let source = match &original {
                None => Source::Unset,
                Some(Input::Variable(id)) => Source::Variable(id.clone()),
                Some(_) => Source::Fixed,
            };
            let parts = match &original {
                Some(Input::TextParts(parts)) => log_parts::normalized(parts),
                Some(Input::Text(value)) => vec![MessagePart::Literal(value.clone())],
                _ => Vec::new(),
            };
            let value = match &original {
                Some(Input::TextParts(_)) => match parts.last() {
                    Some(MessagePart::Literal(value)) => value.clone(),
                    _ => String::new(),
                },
                Some(Input::Text(value) | Input::FilePath(value) | Input::FolderPath(value)) => {
                    value.clone()
                }
                Some(Input::Integer(value)) => value.to_string(),
                Some(Input::Date(value)) => value.to_string(),
                _ => String::new(),
            };
            let field = (supports_fixed(port.ty) && port.ty != Scalar::Boolean).then(|| {
                cx.new(|cx| {
                    if port.ty == Scalar::Text {
                        let mut input = TextInput::multiline(
                            theme,
                            &value,
                            locale.label(ENTER_TEXT),
                            locale.label(ENTER_TEXT),
                            cx,
                        )
                        .with_accessible_name(name.clone())
                        .with_initial_caret(value.len());
                        input.set_inline_slot(parts.iter().any(|part| part.reference().is_some()));
                        return input;
                    }
                    let label = locale.label(FIXED);
                    let input = if matches!(port.ty, Scalar::FilePath | Scalar::FolderPath) {
                        TextInput::multiline(theme, &value, "", label, cx)
                    } else {
                        TextInput::single_line(theme, &value, label, cx)
                    };
                    input
                        .for_a_form(12.)
                        .with_accessible_name(format!("{name} · {label}"))
                })
            });
            let text = field
                .as_ref()
                .filter(|_| port.ty == Scalar::Text)
                .map(|field| {
                    log_parts::Editor::from_parts(
                        &parts,
                        mixed_choices.clone(),
                        pin.session.clone(),
                        Some(port.id.clone()),
                        field,
                        cx,
                    )
                });
            let focus = || cx.focus_handle().tab_stop(true);
            let choices = grouped
                .iter()
                .find(|(ty, _)| *ty == port.ty)
                .map_or(&empty_choices, |(_, choices)| choices)
                .clone();
            ports.push(Port {
                id: port.id.clone(),
                name,
                ty: port.ty,
                boolean: matches!(original, Some(Input::Boolean(true))),
                original,
                source,
                unset: focus(),
                fixed: focus(),
                choose: focus(),
                text,
                boolean_focus: [focus(), focus()],
                field,
                choices,
            });
        }
        Ok(Self {
            pin,
            target: draft.binding_target().ok_or(Msg::FormStale)?,
            title: callee.map_or_else(|| subflow.as_str().to_owned(), |callee| callee.name.clone()),
            ports,
            variable_labels,
            variable_picker: None,
            text_picker_port: None,
            text_labels,
            empty: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        })
    }

    pub(super) fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        if self.ports.is_empty() {
            return vec![self.empty.clone()];
        }
        self.ports
            .iter()
            .enumerate()
            .flat_map(|(index, port)| port.controls(self.variable_picker_at(index), cx))
            .collect()
    }

    fn variable_picker_at(&self, index: usize) -> Option<&VariablePicker> {
        self.variable_picker
            .as_ref()
            .filter(|picker| picker.port == index)
    }

    fn retire_text_picker(&mut self, cx: &mut App) {
        if let Some(index) = self.text_picker_port.take() {
            let port = &mut self.ports[index];
            if let (Some(text), Some(field)) = (&mut port.text, &port.field) {
                text.retire_query(field, cx);
            }
        }
    }

    fn sync_text_picker(&mut self, index: usize, cx: &mut Context<Studio>) {
        let port = &self.ports[index];
        let active = port.source == Source::Fixed
            && port
                .text
                .as_ref()
                .zip(port.field.as_ref())
                .is_some_and(|(text, field)| text.has_query(field.read(cx)));
        if active {
            self.variable_picker = None;
            if self.text_picker_port != Some(index) {
                self.retire_text_picker(cx);
                self.text_picker_port = Some(index);
                self.ports[index]
                    .text
                    .as_mut()
                    .unwrap()
                    .set_call_picker(true, cx);
            }
        } else if self.text_picker_port == Some(index) {
            self.text_picker_port = None;
            self.ports[index]
                .text
                .as_mut()
                .unwrap()
                .set_call_picker(false, cx);
        }
    }

    pub(super) fn first_focus(&self) -> FocusHandle {
        self.ports
            .first()
            .map_or(&self.empty, |port| &port.unset)
            .clone()
    }

    pub(super) fn is_composing(&self, cx: &App) -> bool {
        self.ports
            .iter()
            .filter_map(|port| port.field.as_ref())
            .any(|input| input.read(cx).is_composing())
    }

    pub(super) fn reveal_focus(&self, window: &Window, cx: &App) {
        for (index, port) in self.ports.iter().enumerate() {
            let picker = self.variable_picker_at(index);
            if port
                .controls(picker, cx)
                .iter()
                .any(|focus| focus.is_focused(window))
            {
                self.scroll.scroll_to_item(index);
                if let Some(picker) = picker
                    && let Some(index) = picker
                        .controls
                        .iter()
                        .position(|focus| focus.is_focused(window))
                {
                    picker.scroll.scroll_to_item(index);
                }
                if let (Some(text), Some(field)) = (&port.text, &port.field) {
                    text.reveal_focus(field, window, cx);
                }
                break;
            }
        }
    }

    fn values(&self, cx: &App) -> Result<BTreeMap<Id, Input>, Msg> {
        let mut inputs = BTreeMap::new();
        for port in &self.ports {
            if let Some(value) = port.value(cx)? {
                inputs.insert(port.id.clone(), value);
            }
        }
        Ok(inputs)
    }
}

impl Studio {
    pub(super) fn edit_call(
        &mut self,
        restore: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The chosen step shows its form also in a window that is not in front.
        if self.blocked(cx) || !self.may_open_form(window) {
            return;
        }
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let Some(draft) = self
            .document
            .editable()
            .filter(|draft| draft.additional_steps.is_empty())
        else {
            return;
        };
        let after = draft.target_after_selection();
        let form = match CallForm::new(draft, pin, self.theme(), self.locale, cx) {
            Ok(form) => form,
            Err(msg) => {
                self.set_notice(msg, true);
                cx.notify();
                return;
            }
        };
        self.open_picker(after, Some(restore), true, window, cx);
        if let Some(picker) = &mut self.picker {
            let first = form.first_focus();
            picker.phase = Phase::Call(Box::new(form));
            window.focus(&first, cx);
            cx.notify();
        }
    }

    pub(super) fn submit_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else { return };
        let Phase::Call(form) = &picker.phase else {
            return;
        };
        if form.is_composing(cx) {
            return;
        }
        let result = if form.pin.matches(self) {
            let draft = self.document.editable_mut().expect("matched Call draft");
            form.values(cx)
                .and_then(|values| draft.set_call_inputs(&form.target, values))
        } else {
            Err(Msg::FormStale)
        };
        match result {
            Ok(changed) => {
                if changed {
                    self.set_heard(Msg::ActionUpdated);
                }
                self.close_picker(window, cx);
            }
            Err(msg) => {
                self.picker.as_mut().expect("open Call form").error = Some(self.locale.label(msg));
                cx.notify();
            }
        }
    }

    fn call_text(&self, input: &Entity<TextInput>, cx: &App) -> Option<&log_parts::Editor> {
        let Phase::Call(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        if !form.pin.matches(self) || form.is_composing(cx) {
            return None;
        }
        form.ports
            .iter()
            .find(|port| port.source == Source::Fixed && port.field.as_ref() == Some(input))?
            .text
            .as_ref()
    }

    pub(super) fn sync_call_text_picker(
        &mut self,
        port_id: &Id,
        input: &Entity<TextInput>,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &self.picker else { return };
        let Phase::Call(form) = &picker.phase else {
            return;
        };
        if !form.pin.matches(self) {
            return;
        }
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Call(form) = &mut picker.phase else {
            return;
        };
        if let Some(index) = form
            .ports
            .iter()
            .position(|port| &port.id == port_id && port.field.as_ref() == Some(input))
        {
            form.sync_text_picker(index, cx);
        }
    }

    pub(super) fn change_call_text(
        &mut self,
        change: log_parts::Change,
        input: &Entity<TextInput>,
        visit: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || self.call_text(input, cx).is_none() {
            return;
        }
        let picker = self.picker.as_mut().expect("open Call form");
        let Phase::Call(form) = &mut picker.phase else {
            return;
        };
        let Some(index) = form
            .ports
            .iter()
            .position(|port| port.field.as_ref() == Some(input))
        else {
            return;
        };
        let Some(text) = form.ports[index].text.as_mut() else {
            return;
        };
        if let Some(result) = text.change(change, input, visit, window, cx) {
            if form.text_picker_port != Some(index) {
                form.retire_text_picker(cx);
            }
            form.variable_picker = None;
            form.sync_text_picker(index, cx);
            picker.error = result.err().map(|msg| self.locale.label(msg));
            cx.notify();
        }
    }

    fn call_text_key(
        &mut self,
        accept: bool,
        input: &Entity<TextInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(text) = self.call_text(input, cx) else {
            return false;
        };
        let Some(change) = text.key_change(accept, input.read(cx)) else {
            return false;
        };
        if let Some(change) = change {
            self.change_call_text(change, input, &text.visit(), window, cx);
        }
        true
    }

    fn call_text_field(
        &self,
        form: &CallForm,
        text: &log_parts::Editor,
        input: &Entity<TextInput>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label_part = |part: &MessagePart| {
            part.reference()
                .and_then(|(id, ty)| {
                    form.text_labels
                        .get(id)
                        .filter(|(declared, _)| *declared == ty)
                })
                .map_or_else(
                    || {
                        self.locale
                            .label(Msg::Source("Missing source", "Thiếu nguồn"))
                            .into()
                    },
                    |(_, label)| label.clone(),
                )
        };
        let enter_field = input.clone();
        let escape_field = input.clone();
        div()
            .id("call-compose-text")
            .key_context("CallText")
            .on_action(
                cx.listener(move |this, _: &crate::input::AcceptTextPart, window, cx| {
                    if enter_field.focus_handle(cx).is_focused(window)
                        && this.call_text(&enter_field, cx).is_some()
                        && !this.call_text_key(true, &enter_field, window, cx)
                    {
                        this.submit(window, cx);
                    }
                }),
            )
            .capture_action(cx.listener(move |this, _: &Dismiss, window, cx| {
                if this.call_text_key(false, &escape_field, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.text_parts_controls(text, input, label_part, theme, cx))
    }

    pub(super) fn call_properties(
        &self,
        draft: &Draft,
        node: &Node,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let focus = self.edit_all_focus.clone();
        let node_id = node.id().clone();
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let open = Rc::new(
            move |studio: &mut Studio, window: &mut Window, cx: &mut Context<Studio>| {
                if pin.matches(studio)
                    && focus.is_rendered(window)
                    && studio
                        .document
                        .editable()
                        .and_then(Draft::selected_node)
                        .is_some_and(|node| node.id() == &node_id)
                {
                    studio.edit_call(focus.clone(), window, cx);
                }
            },
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .debug_selector(|| "subflow-size".into())
                    .text_color(rgb(theme.muted))
                    .child(self.count_words(crate::model::called_steps(draft, node))),
            )
            .when(draft.additional_steps.is_empty(), |pane| {
                pane.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.open_subflow_button(draft, node, cx))
                        .child(self.edit_step_button("edit-call-inputs", open, theme, cx)),
                )
            })
            .into_any_element()
    }

    pub(super) fn call_fields(&self, form: &CallForm, theme: Theme, cx: &Context<Self>) -> Div {
        let overflow = form.scroll.max_offset().y >= px(1.);
        let after_layout = form.scroll.clone();
        let owner = cx.entity().downgrade();
        let fields = div()
            .id("call-inputs")
            .debug_selector(|| "call-inputs".into())
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .p_3()
            .when(!form.ports.is_empty(), |pane| pane.pb_2())
            .gap_2()
            .when(form.ports.is_empty(), |pane| {
                pane.child(div().id("call-no-inputs").track_focus(&form.empty).child(
                    self.locale.label(Msg::Source(
                        "This subflow has no inputs.",
                        "Quy trình con này không có đầu vào.",
                    )),
                ))
            })
            .children(
                form.ports
                    .iter()
                    .enumerate()
                    .map(|(index, port)| self.call_port(form, index, port, theme, cx)),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(fields)
            .when(overflow, |body| {
                // Use the existing 12 DIP padding, leaving 4 DIP for focus rings.
                body.child(
                    div()
                        .id("call-scrollbar")
                        .debug_selector(|| "call-scrollbar".into())
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(crate::ui::SCROLLBAR_GUTTER))
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .child(crate::ui::scrollbar(
                            "call-scrollbar-thumb",
                            gpui_component::scroll::ScrollbarAxis::Vertical,
                            &form.scroll,
                        )),
                )
            })
            .child(
                // GPUI measures the scroll range in prepaint. Redraw when
                // opening, resizing or editing changes whether the bar fits.
                canvas(
                    move |_, w, _| {
                        if (after_layout.max_offset().y >= px(1.)) != overflow {
                            w.on_next_frame(move |_, app| {
                                let _ = owner.update(app, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size(px(0.)),
            )
    }

    fn call_port(
        &self,
        form: &CallForm,
        index: usize,
        port: &Port,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let control = |suffix, words: &'static str, selected, focus: &FocusHandle, edit| {
            self.call_control(
                port,
                (suffix, words.to_owned(), selected, focus, edit),
                theme,
                cx,
            )
        };
        let unset = locale.label(UNSET);
        let compose = locale.label(if port.ty == Scalar::Text {
            COMPOSE
        } else {
            FIXED
        });
        let variable = match &port.source {
            Source::Variable(id) => form
                .variable_labels
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.as_str().to_owned()),
            _ => locale.label(VARIABLE).to_owned(),
        };
        div()
            .id(format!("call-port-{}", port.id.as_str()))
            // A focus reveal may align this row with the bottom of the viewport.
            .flex().flex_col().flex_none().gap_1().pb_1()
            .child(div().flex().gap_2().justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(port.name.clone()))
                .child(div().text_color(rgb(theme.muted)).child(variables::type_label(port.ty))))
            .child(div().flex().flex_wrap().gap_1()
                .child(control("unset", unset, port.source == Source::Unset, &port.unset, Edit::Source(Source::Unset)))
                .when(supports_fixed(port.ty), |row| {
                    row.child(control("fixed", compose, port.source == Source::Fixed, &port.fixed, Edit::Source(Source::Fixed)))
                })
                .when(!port.choices.is_empty(), |row| {
                    row.child(self.call_control(port, ("variable", variable.clone(), matches!(port.source, Source::Variable(_)), &port.choose, Edit::ChooseVariable), theme, cx))
                }))
            .when(port.choices.is_empty() && matches!(port.source, Source::Variable(_)), |row| row.child(variable))
            .when(port.source == Source::Fixed && port.ty == Scalar::Boolean, |row| {
                row.child(div().flex().gap_1()
                    .child(control("false", locale.label(Msg::False), !port.boolean, &port.boolean_focus[0], Edit::Boolean(false)))
                    .child(control("true", locale.label(Msg::True), port.boolean, &port.boolean_focus[1], Edit::Boolean(true))))
            })
            .when(port.source == Source::Fixed, |row| {
                if let (Some(text), Some(field)) = (&port.text, &port.field) {
                    row.child(self.call_text_field(form, text, field, theme, cx))
                } else {
                    row.children(port.field.clone())
                }
            })
            .when_some(form.variable_picker_at(index), |row, picker| {
                row.child(div().id("call-available-variables")
                    .flex().flex_col().gap_1().max_h(px(144.))
                    .overflow_y_scroll().track_scroll(&picker.scroll)
                    .children(port.choices.iter().zip(&picker.controls).enumerate().map(|(index, (id, focus))| {
                        self.call_control(port, (id.as_str(), form.variable_labels[id].clone(),
                            matches!(&port.source, Source::Variable(selected) if selected == id),
                            focus, Edit::PickVariable(index)), theme, cx)
                    })))
            })
    }

    fn call_control(
        &self,
        port: &Port,
        (suffix, words, selected, focus, edit): (&str, String, bool, &FocusHandle, Edit),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let port_id = port.id.clone();
        let group = if matches!(edit, Edit::PickVariable(_)) {
            "choice"
        } else {
            "control"
        };
        let selector = format!("call-{group}-{}-{suffix}", port.id.as_str());
        let focus = focus.clone();
        let label = format!("{} · {words}", port.name);
        let kind = if selected {
            Button::Primary
        } else {
            Button::Secondary
        };
        let control = Parts::new(theme, Density::Compact)
            .action(selector.clone(), kind, label)
            .aria_toggled(toggled(selected))
            .when(selected, |button| {
                button.focus_visible(move |style| theme.primary_focus_ring(style))
            })
            .flex_none()
            .max_w_full()
            .debug_selector(move || selector.clone())
            .track_focus(&focus)
            .child(words);
        in_memory_run::pressed(control, cx, move |studio, window, cx| {
            studio.change_call_control(&port_id, &focus, &edit, window, cx);
        })
    }

    fn change_call_control(
        &mut self,
        port_id: &Id,
        focus: &FocusHandle,
        edit: &Edit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let Phase::Call(form) = &mut picker.phase else {
            return;
        };
        let Some(index) = form.ports.iter().position(|port| &port.id == port_id) else {
            return;
        };
        let active = form.variable_picker_at(index);
        let port = &form.ports[index];
        let edit = if let Edit::PickVariable(choice) = edit {
            // Only the current visit owns this handle, even after reopening the same port.
            if active.and_then(|picker| picker.controls.get(*choice)) != Some(focus) {
                return;
            }
            Edit::Source(Source::Variable(port.choices[*choice].clone()))
        } else {
            if !port.controls(None, cx).contains(focus) {
                return;
            }
            edit.clone()
        };
        if !focus.is_rendered(window) || form.is_composing(cx) {
            return;
        }
        let expanded = active.is_some();
        form.variable_picker = None;
        form.retire_text_picker(cx);
        let port = &mut form.ports[index];
        let next = match edit {
            Edit::Source(source) => {
                if port.source != source
                    && let (Some(text), Some(field)) = (&mut port.text, &port.field)
                {
                    text.retire_query(field, cx);
                }
                let next = match &source {
                    Source::Variable(_) => port.choose.clone(),
                    Source::Fixed => port.field.as_ref().map_or_else(
                        || port.boolean_focus[usize::from(port.boolean)].clone(),
                        |field| field.focus_handle(cx),
                    ),
                    _ => focus.clone(),
                };
                port.source = source;
                next
            }
            Edit::ChooseVariable => {
                if !expanded {
                    form.variable_picker = Some(VariablePicker {
                        port: index,
                        controls: port
                            .choices
                            .iter()
                            .map(|_| cx.focus_handle().tab_stop(true))
                            .collect(),
                        scroll: ScrollHandle::new(),
                    });
                }
                focus.clone()
            }
            Edit::Boolean(value) => {
                port.boolean = value;
                focus.clone()
            }
            Edit::PickVariable(_) => unreachable!("resolved above"),
        };
        picker.error = None;
        window.focus(&next, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "call_form_test.rs"]
mod tests;
