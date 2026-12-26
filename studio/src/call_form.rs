//! Edit the arguments of a saved Call as one Editor transaction.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_editor::{Date, Input, Scalar};
use std::collections::BTreeMap;

pub(super) const TITLE: Msg = Msg::Source("Edit subflow inputs", "Sửa đầu vào quy trình con");
const FIXED: Msg = Msg::Source("Fixed value", "Giá trị cố định");
const VARIABLE: Msg = Msg::Source("Choose variable", "Chọn biến");
const UNSET: Msg = Msg::Source("No value", "Chưa có giá trị");
const MIXED: Msg = Msg::Source("Saved text with variables", "Văn bản đã lưu có biến");

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Unset,
    Fixed,
    Variable(Id),
    Mixed,
}

#[derive(Clone)]
enum Edit {
    Source(Source),
    ChooseVariable,
    Boolean(bool),
}

struct Choice {
    id: Id,
    label: String,
    focus: FocusHandle,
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
    mixed: FocusHandle,
    boolean: bool,
    boolean_focus: [FocusHandle; 2],
    field: Option<Entity<TextInput>>,
    choices: Rc<[Choice]>,
    variable_open: bool,
    variable_scroll: ScrollHandle,
}

impl Port {
    fn controls(&self, cx: &App) -> Vec<FocusHandle> {
        let mut controls = vec![self.unset.clone()];
        if supports_fixed(self.ty) {
            controls.push(self.fixed.clone());
        }
        if matches!(self.original, Some(Input::TextParts(_))) {
            controls.push(self.mixed.clone());
        }
        if !self.choices.is_empty() {
            controls.push(self.choose.clone());
        }
        if self.variable_open {
            controls.extend(self.choices.iter().map(|choice| choice.focus.clone()));
        }
        if self.source == Source::Fixed {
            if self.ty == Scalar::Boolean {
                controls.extend(self.boolean_focus.iter().cloned());
            } else if let Some(field) = &self.field {
                controls.push(field.focus_handle(cx));
            }
        }
        controls
    }

    fn value(&self, cx: &App) -> Result<Option<Input>, Msg> {
        match &self.source {
            Source::Unset => Ok(None),
            Source::Mixed => Ok(self.original.clone()),
            Source::Variable(id) => Ok(Some(Input::Variable(id.clone()))),
            Source::Fixed if self.ty == Scalar::Boolean => Ok(Some(Input::Boolean(self.boolean))),
            Source::Fixed => {
                let value = self.field.as_ref().ok_or(Msg::FormStale)?.read(cx).value();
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
    empty: FocusHandle,
    scroll: ScrollHandle,
}

impl CallForm {
    fn new(
        draft: &Draft,
        pin: DraftPin,
        theme: Theme,
        locale: Locale,
        cx: &mut App,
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
        let mut ports = Vec::new();
        let mut choices_by_type: HashMap<&str, Rc<[Choice]>> = HashMap::new();
        for port in signature.inputs() {
            let original = inputs.get(&port.id).cloned();
            let source = match &original {
                None => Source::Unset,
                Some(Input::Variable(id)) => Source::Variable(id.clone()),
                Some(Input::TextParts(_)) => Source::Mixed,
                Some(_) => Source::Fixed,
            };
            let value = match &original {
                Some(Input::Text(value) | Input::FilePath(value) | Input::FolderPath(value)) => {
                    value.clone()
                }
                Some(Input::Integer(value)) => value.to_string(),
                Some(Input::Date(value)) => value.to_string(),
                _ => String::new(),
            };
            let field = (supports_fixed(port.ty) && port.ty != Scalar::Boolean).then(|| {
                cx.new(|cx| {
                    let label = locale.label(FIXED);
                    let input = if matches!(
                        port.ty,
                        Scalar::Text | Scalar::FilePath | Scalar::FolderPath
                    ) {
                        TextInput::multiline(theme, &value, "", label, cx)
                    } else {
                        TextInput::single_line(theme, &value, label, cx)
                    };
                    input
                        .for_a_form(12.)
                        .with_accessible_name(format!("{} · {label}", port.name))
                })
            });
            let mut focus = || cx.focus_handle().tab_stop(true);
            let choices = choices_by_type
                .entry(variables::type_label(port.ty))
                .or_insert_with(|| {
                    sources
                        .iter()
                        .filter(|candidate| candidate.ty == port.ty)
                        .map(|candidate| Choice {
                            id: candidate.id.clone(),
                            label: file_form::variable_label(candidate, &names),
                            focus: focus(),
                        })
                        .collect()
                })
                .clone();
            ports.push(Port {
                id: port.id.clone(),
                name: port.name.clone(),
                ty: port.ty,
                boolean: matches!(original, Some(Input::Boolean(true))),
                original,
                source,
                unset: focus(),
                fixed: focus(),
                choose: focus(),
                mixed: focus(),
                boolean_focus: [focus(), focus()],
                field,
                choices,
                variable_open: false,
                variable_scroll: ScrollHandle::new(),
            });
        }
        Ok(Self {
            pin,
            target: draft.binding_target().ok_or(Msg::FormStale)?,
            title: callee.map_or_else(|| subflow.as_str().to_owned(), |callee| callee.name.clone()),
            ports,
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
            .flat_map(|port| port.controls(cx))
            .collect()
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
            if port
                .controls(cx)
                .iter()
                .any(|focus| focus.is_focused(window))
            {
                // The subflow title is the first child of the scroll area.
                self.scroll.scroll_to_item(index + 1);
                if port.variable_open
                    && let Some(index) = port
                        .choices
                        .iter()
                        .position(|choice| choice.focus.is_focused(window))
                {
                    port.variable_scroll.scroll_to_item(index);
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
        if self.blocked(cx) || !window.is_window_active() {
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
                    self.set_notice(Msg::ActionUpdated, false);
                }
                self.close_picker(window, cx);
            }
            Err(msg) => {
                self.picker.as_mut().expect("open Call form").error = Some(self.locale.label(msg));
                cx.notify();
            }
        }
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
            .gap_2()
            .items_start()
            .child(Self::property_value(
                &crate::model::call_words(draft, node, self.locale),
                theme,
            ))
            .when(draft.additional_steps.is_empty(), |pane| {
                pane.child(self.edit_step_button("edit-call-inputs", open, theme, cx))
            })
            .into_any_element()
    }

    pub(super) fn call_fields(
        &self,
        form: &CallForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("call-inputs")
            .debug_selector(|| "call-inputs".into())
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .p_3()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(form.title.clone()),
            )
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
                    .map(|port| self.call_port(port, theme, cx)),
            )
    }

    fn call_port(&self, port: &Port, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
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
        let variable = match &port.source {
            Source::Variable(id) => port
                .choices
                .iter()
                .find(|choice| &choice.id == id)
                .map(|choice| choice.label.clone())
                .or_else(|| {
                    self.document
                        .editable()?
                        .variable_name(id)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| id.as_str().to_owned()),
            _ => locale.label(VARIABLE).to_owned(),
        };
        div()
            .id(("call-port", port.id.as_str().to_owned()))
            .flex().flex_col().flex_none().gap_1()
            .child(div().flex().gap_2().justify_between()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(port.name.clone()))
                .child(div().text_color(rgb(theme.muted)).child(variables::type_label(port.ty))))
            .child(div().flex().flex_wrap().gap_1()
                .child(control("unset", unset, port.source == Source::Unset, &port.unset, Edit::Source(Source::Unset)))
                .when(supports_fixed(port.ty), |row| {
                    row.child(control("fixed", locale.label(FIXED), port.source == Source::Fixed, &port.fixed, Edit::Source(Source::Fixed)))
                })
                .when(matches!(port.original, Some(Input::TextParts(_))), |row| {
                    // The staged value stays typed for the shared Log control.
                    row.child(control("mixed", locale.label(MIXED), port.source == Source::Mixed, &port.mixed, Edit::Source(Source::Mixed)))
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
            .when(port.source == Source::Fixed, |row| row.children(port.field.clone()))
            .when(port.variable_open, |row| {
                row.child(div().id("call-available-variables")
                    .flex().flex_col().gap_1().max_h(px(144.))
                    .overflow_y_scroll().track_scroll(&port.variable_scroll)
                    .children(port.choices.iter().map(|choice| {
                        self.call_control(port, (choice.id.as_str(), choice.label.clone(),
                            matches!(&port.source, Source::Variable(id) if id == &choice.id),
                            &choice.focus, Edit::Source(Source::Variable(choice.id.clone()))), theme, cx)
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
        let group = if matches!(edit, Edit::Source(Source::Variable(_))) {
            "choice"
        } else {
            "control"
        };
        let selector = format!("call-{group}-{}-{suffix}", port.id.as_str());
        let focus = focus.clone();
        let label = format!("{} · {words}", port.name);
        let control = Parts::new(theme, Density::Compact)
            .action(selector.clone(), Button::Secondary, label)
            .aria_toggled(toggled(selected))
            .when(selected, |button| {
                button
                    .bg(rgb(theme.ink))
                    .text_color(rgb(theme.accent_on))
                    .focus_visible(move |style| theme.primary_focus_ring(style))
            })
            .flex_none()
            .max_w_full()
            .debug_selector(move || selector.clone())
            .track_focus(&focus)
            .child(words);
        in_memory_run::pressed(control, cx, move |studio, window, cx| {
            let Some(picker) = studio.picker.as_mut() else {
                return;
            };
            let Phase::Call(form) = &mut picker.phase else {
                return;
            };
            let Some(index) = form.ports.iter().position(|port| port.id == port_id) else {
                return;
            };
            if !focus.is_rendered(window)
                || !form.ports[index].controls(cx).contains(&focus)
                || form.is_composing(cx)
            {
                return;
            }
            let expanded = form.ports[index].variable_open;
            for port in &mut form.ports {
                port.variable_open = false;
            }
            let port = &mut form.ports[index];
            let next = match &edit {
                Edit::Source(source) => {
                    port.source = source.clone();
                    match source {
                        Source::Variable(_) => port.choose.clone(),
                        Source::Fixed => port.field.as_ref().map_or_else(
                            || port.boolean_focus[usize::from(port.boolean)].clone(),
                            |field| field.focus_handle(cx),
                        ),
                        _ => focus.clone(),
                    }
                }
                Edit::ChooseVariable => {
                    port.variable_open = !expanded;
                    focus.clone()
                }
                Edit::Boolean(value) => {
                    port.boolean = *value;
                    focus.clone()
                }
            };
            picker.error = None;
            window.focus(&next, cx);
            cx.notify();
        })
    }
}

#[cfg(test)]
#[path = "call_form_test.rs"]
mod tests;
