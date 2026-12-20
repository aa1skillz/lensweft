//! Imported File Info authoring only. The path is inert data, never a file handle.
use super::*;
use lensweft_catalog::{Choices, Effect, Field, FieldType};
use lensweft_editor::{Input, Variable, workflow::DraftEditError};

const ACTION: (&str, u32) = ("file.info", 1);

fn fields() -> Option<(&'static Field, &'static Field)> {
    let entry = lensweft_catalog::resolve(ACTION.0, Some(ACTION.1)).ok()?;
    let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
        return None;
    };
    let [path, output] = descriptor.fields else {
        return None;
    };
    (descriptor.effect == Effect::Read
        && descriptor.capabilities == ["file.read"]
        && (&path.role, path.key, &path.ty)
            == (&lensweft_catalog::Role::Input, "path", &FieldType::FilePath)
        && (&output.role, output.key, &output.ty)
            == (&lensweft_catalog::Role::Output, "info", &FieldType::Record)
        && [path, output]
            .iter()
            .all(|f| f.required && f.choices == Choices::Unspecified))
    .then_some((path, output))
}

fn declared<'a>(variables: &'a [Variable], id: &Id, field: &Field) -> Option<&'a Variable> {
    let mut exact = variables.iter().filter(|v| &v.id == id);
    let one = exact.next()?;
    (exact.next().is_none() && one.validate_reference(field).is_ok()).then_some(one)
}

fn saved(draft: &Draft) -> Option<(&Input, &Id)> {
    let Node::Action {
        action: action @ Action::Catalog(step),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != ACTION {
        return None;
    }
    let (path, output) = fields()?;
    let variables = draft.document().variables();
    let binding = step.bindings().inputs.get(path.key)?;
    match binding {
        Input::FilePath(_) => {}
        Input::Variable(id) => {
            declared(variables, id, path)?;
        }
        _ => return None,
    }
    let destination = step.bindings().outputs.get(output.key)?;
    declared(variables, destination, output)?;
    Some((binding, destination))
}

fn next_choice<'a>(variables: &'a [Variable], selected: Option<&Id>) -> Option<&'a Variable> {
    let (path, _) = fields()?;
    let start = if let Some(selected) = selected {
        // A retired selection must not silently become the first eligible input.
        declared(variables, selected, path)?;
        variables.iter().position(|v| &v.id == selected)? + 1
    } else {
        0
    };
    variables[start..]
        .iter()
        .chain(&variables[..start])
        .find(|v| {
            Some(&v.id) != selected
                && v.validate_reference(path).is_ok()
                && declared(variables, &v.id, path).is_some()
        })
}

// C42's strictly directed movement; never recover a retired selected ID.
#[derive(Clone, Copy)]
enum RecordStep {
    Next,
    Previous,
    First,
    Last,
}

fn step_record<'a>(variables: &'a [Variable], selected: &Id, step: RecordStep) -> Option<&'a Id> {
    let (_, field) = fields()?;
    declared(variables, selected, field)?;
    let mut eligible = variables
        .iter()
        .filter(|variable| variable.validate_reference(field).is_ok())
        .map(|variable| &variable.id);
    let candidate = match step {
        RecordStep::Next => cyclic_adjacent(eligible, selected)?,
        RecordStep::Previous => cyclic_adjacent(eligible.rev(), selected)?,
        RecordStep::First => eligible.next()?,
        RecordStep::Last => eligible.next_back()?,
    };
    declared(variables, candidate, field).map(|variable| &variable.id)
}

fn cyclic_adjacent<'a>(mut choices: impl Iterator<Item = &'a Id>, selected: &Id) -> Option<&'a Id> {
    let first = choices.next()?;
    if first != selected {
        choices.find(|id| *id == selected)?;
    }
    Some(choices.next().unwrap_or(first))
}

struct Pin {
    session: Rc<()>,
    target: BindingTarget,
    original: Input,
    output: Id,
}

impl Pin {
    fn current(session: &Rc<()>, draft: &Draft) -> Option<Rc<Self>> {
        let (original, output) = saved(draft)?;
        Some(Rc::new(Self {
            session: session.clone(),
            target: draft.binding_target()?,
            original: original.clone(),
            output: output.clone(),
        }))
    }

    fn matches(&self, session: &Rc<()>, draft: &Draft) -> bool {
        Rc::ptr_eq(&self.session, session)
            && draft.binding_target().as_ref() == Some(&self.target)
            && saved(draft) == Some((&self.original, &self.output))
    }
}

pub(super) struct Edit {
    pin: Rc<Pin>,
    variable: bool,
    selected: Option<Id>,
    record: Option<Id>,
    mode_focus: FocusHandle,
    variable_focus: FocusHandle,
}

impl Edit {
    pub(super) fn focus_controls<'a>(
        &'a self,
        input: &'a FocusHandle,
        window: &Window,
    ) -> Vec<&'a FocusHandle> {
        if self.record.is_some() {
            return vec![&self.variable_focus];
        }

        // Do not Tab into the hidden literal or the passive singleton label.
        let mut controls = Vec::with_capacity(2);
        if self.mode_focus.is_rendered(window) {
            controls.push(&self.mode_focus);
        }
        let value = if self.variable {
            &self.variable_focus
        } else {
            input
        };
        if value.is_rendered(window) {
            controls.push(value);
        }
        controls
    }

    fn path_retry_focus<'a>(
        &'a self,
        input: &'a FocusHandle,
        cancel: &'a FocusHandle,
        window: &Window,
    ) -> &'a FocusHandle {
        let current = if self.variable {
            &self.variable_focus
        } else {
            input
        };
        if current.is_rendered(window) {
            current
        } else if self.mode_focus.is_rendered(window) {
            &self.mode_focus
        } else {
            cancel
        }
    }

    fn staged(&self, value: &str, variables: &[Variable]) -> Option<Input> {
        if self.variable {
            let (path, _) = fields()?;
            let selected = self.selected.as_ref()?;
            declared(variables, selected, path)?;
            Some(Input::Variable(selected.clone()))
        } else {
            // Never use trim's result as the value. A legacy blank can be kept
            // only when its saved variant and every byte are unchanged.
            (!value.trim().is_empty()
                || matches!(&self.pin.original, Input::FilePath(old) if old == value))
            .then(|| Input::FilePath(value.to_owned()))
        }
    }
}

impl Studio {
    pub(super) fn begin_current_file_info(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pin) = self
            .document
            .editable()
            .and_then(|d| Pin::current(&self.document_session, d))
        else {
            return false;
        };
        self.begin_file_info(pin, false, window, cx);
        true
    }

    fn begin_file_info(
        &mut self,
        pin: Rc<Pin>,
        record: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || !self.show_panel(Panel::Properties, window)
            || !self
                .document
                .editable()
                .is_some_and(|draft| pin.matches(&self.document_session, draft))
        {
            return;
        }
        let (value, selected) = if record {
            let variables = self
                .document
                .editable()
                .expect("checked")
                .document()
                .variables();
            if step_record(variables, &pin.output, RecordStep::Next)
                .is_none_or(|next| next == &pin.output)
            {
                return;
            }
            ("", None)
        } else {
            match &pin.original {
                Input::FilePath(value) => (value.as_str(), None),
                Input::Variable(id) => ("", Some(id.clone())),
                _ => return,
            }
        };
        let label = self.locale.label(Msg::FieldPath);
        let input = cx.new(|cx| TextInput::multiline(self.theme(), value, label, label, cx));
        let variable = selected.is_some();
        let state = Edit {
            pin: pin.clone(),
            variable,
            selected,
            record: record.then(|| pin.output.clone()),
            mode_focus: cx.focus_handle().tab_stop(true),
            variable_focus: cx.focus_handle().tab_stop(true),
        };
        self.cancel_resize();
        self.cancel_navigation();
        cx.stop_active_drag(window);
        let focus = if record {
            state.variable_focus.clone()
        } else if variable {
            if next_choice(
                self.document
                    .editable()
                    .expect("checked")
                    .document()
                    .variables(),
                state.selected.as_ref(),
            )
            .is_some()
            {
                state.variable_focus.clone()
            } else {
                state.mode_focus.clone()
            }
        } else {
            input.focus_handle(cx)
        };
        window.focus(&focus, cx);
        self.property = Some(MessageEdit {
            json: None,
            file_info: Some(state),
            standalone_repair: None,
            cancel: cx.focus_handle().tab_stop(true),
            apply: cx.focus_handle().tab_stop(true),
            target: pin.target.clone(),
            input,
            error: None,
        });
        cx.notify();
    }

    fn current_file_info_edit(&self, pin: &Rc<Pin>) -> bool {
        self.property
            .as_ref()
            .and_then(|p| p.file_info.as_ref())
            .is_some_and(|e| Rc::ptr_eq(pin, &e.pin))
    }

    fn choose_file_info(
        &mut self,
        pin: &Rc<Pin>,
        choose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.current_file_info_edit(pin) || self.file_busy {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !pin.matches(&self.document_session, draft) {
            return;
        }
        let variables = draft.document().variables();
        let edit = self.property.as_mut().expect("checked");
        let state = edit.file_info.as_mut().expect("checked");
        if edit.input.read(cx).is_composing() || state.record.is_some() {
            return;
        }
        if choose {
            if !state.variable {
                return;
            }
            let Some(next) = next_choice(variables, state.selected.as_ref()) else {
                return;
            };
            state.selected = Some(next.id.clone());
            if next_choice(variables, state.selected.as_ref()).is_none() {
                window.focus(&state.mode_focus, cx);
            }
        } else {
            if !state.variable && next_choice(variables, None).is_none() {
                return;
            }
            state.variable = !state.variable;
            if state.variable
                && let Some(id) = &state.selected
                && fields().is_some_and(|(path, _)| declared(variables, id, path).is_none())
            {
                state.selected = None;
            }
            window.focus(&state.mode_focus, cx);
        }
        edit.error = None;
        cx.notify();
    }

    fn move_file_info_record(
        &mut self,
        pin: &Rc<Pin>,
        step: RecordStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.current_file_info_edit(pin) || self.file_busy {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !pin.matches(&self.document_session, draft) {
            return;
        }
        let edit = self.property.as_mut().expect("current");
        let state = edit.file_info.as_mut().expect("current");
        let Some(selected) = state.record.as_ref() else {
            return;
        };
        let Some(next) = step_record(draft.document().variables(), selected, step)
            .filter(|next| *next != selected)
        else {
            return;
        };
        state.record = Some(next.clone());
        edit.error = None;
        window.focus(&state.variable_focus, cx);
        cx.notify();
    }

    pub(super) fn finish_file_info(
        &mut self,
        apply: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.property.as_mut() else {
            return;
        };
        let Some(state) = edit.file_info.as_ref() else {
            return;
        };
        if self.file_busy || edit.input.read(cx).is_composing() {
            return;
        }
        if !self
            .document
            .editable()
            .is_some_and(|draft| state.pin.matches(&self.document_session, draft))
        {
            self.property = None;
            self.set_notice(Msg::FormStale, true);
            window.focus(&self.properties_trigger, cx);
            cx.notify();
            return;
        }
        let record = state.record.is_some();
        if apply && let Some(selected) = &state.record {
            let draft = self.document.editable_mut().expect("checked");
            let (_, output) = fields().expect("current pin already proved descriptor");
            if declared(draft.document().variables(), selected, output).is_none() {
                edit.error = Some(self.locale.label(Msg::BindingUnavailable));
                window.focus(&edit.cancel, cx);
                cx.notify();
                return;
            }
            if selected != &state.pin.output {
                match draft.set_saved_file_info_record(&state.pin.target, selected.clone()) {
                    Ok(true) => self.set_notice(Msg::ActionUpdated, false),
                    Ok(false) => {}
                    Err(message) => {
                        edit.error = Some(self.locale.label(message));
                        window.focus(&edit.cancel, cx);
                        cx.notify();
                        return;
                    }
                }
            }
        } else if apply {
            let draft = self.document.editable_mut().expect("checked");
            let Some(value) =
                state.staged(edit.input.read(cx).value(), draft.document().variables())
            else {
                edit.error = Some(self.locale.label(Msg::BindingUnavailable));
                let input = edit.input.focus_handle(cx);
                window.focus(state.path_retry_focus(&input, &edit.cancel, window), cx);
                cx.notify();
                return;
            };
            if value != state.pin.original {
                match draft.set_saved_file_info_path(&state.pin.target, value) {
                    Ok(true) => self.set_notice(Msg::ActionUpdated, false),
                    Ok(false) => {}
                    Err(DraftEditError::WireTooLarge) => {
                        edit.error = Some(self.locale.label(Msg::Source(
                            "This edit would exceed the workflow size limit. Remove some content and try again.",
                            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                        )));
                        let input = edit.input.focus_handle(cx);
                        window.focus(state.path_retry_focus(&input, &edit.cancel, window), cx);
                        cx.notify();
                        return;
                    }
                    Err(DraftEditError::Edit(_)) => {
                        edit.error = Some(self.locale.label(Msg::BindingUnavailable));
                        window.focus(&edit.cancel, cx);
                        cx.notify();
                        return;
                    }
                }
            }
        }
        self.property = None;
        let focus = if self.show_panel(Panel::Properties, window) {
            if record {
                &self.file_focus[1]
            } else {
                &self.message_focus
            }
        } else {
            &self.properties_trigger
        };
        window.focus(focus, cx);
        cx.notify();
    }

    fn file_info_footer(
        &self,
        edit: &MessageEdit,
        state: &Edit,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let cancel_pin = state.pin.clone();
        let apply_pin = state.pin.clone();
        div()
            .flex()
            .gap_2()
            .flex_wrap()
            .child(
                button(theme, "cancel-message")
                    .debug_selector(|| "cancel-message".into())
                    .track_focus(&edit.cancel)
                    .key_context("PickerCancel")
                    .px_2()
                    .child(self.locale.label(Msg::Cancel))
                    .on_click(cx.listener(move |this, _, w, c| {
                        if this.current_file_info_edit(&cancel_pin) {
                            this.finish_file_info(false, w, c);
                        }
                    })),
            )
            .child(
                button(theme, "apply-message")
                    .debug_selector(|| "apply-message".into())
                    .track_focus(&edit.apply)
                    .key_context("MessageApply")
                    .px_2()
                    .child(self.locale.label(Msg::Apply))
                    .on_click(cx.listener(move |this, _, w, c| {
                        if this.current_file_info_edit(&apply_pin) {
                            this.finish_file_info(true, w, c);
                        }
                    })),
            )
    }

    fn file_info_record_editor(
        &self,
        edit: &MessageEdit,
        state: &Edit,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = state.record.as_ref().expect("record route");
        let (_, field) = fields().expect("validated pin");
        let name = self
            .locale
            .label(Msg::Source("File Info destination", "Đích thông tin tệp"));
        let caption = declared(draft.document().variables(), selected, field)
            .map(|var| format!("{} · {}", var.name, var.id.as_str()))
            .unwrap_or_else(|| self.locale.label(Msg::BindingUnavailable).to_owned());
        let key_pin = state.pin.clone();
        let click_pin = state.pin.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(name)
            .child(
                // Native button activation is on release. Do not capture Enter/Space
                // with ActivateChoice; held events must not cycle a staged destination.
                button(theme, "file-info-destination-choice")
                    .debug_selector(|| "file-info-destination-choice".into())
                    .track_focus(&state.variable_focus)
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .aria_keyshortcuts("ArrowUp ArrowDown Home End")
                    .aria_label(format!("{name} · {caption}"))
                    .child(div().min_w_0().truncate().child(caption))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, c| {
                        if event.keystroke.modifiers != gpui::Modifiers::default() {
                            return;
                        }
                        let step = match event.keystroke.key.as_str() {
                            "up" => RecordStep::Previous,
                            "down" => RecordStep::Next,
                            "home" => RecordStep::First,
                            "end" => RecordStep::Last,
                            _ => return,
                        };
                        this.move_file_info_record(&key_pin, step, w, c);
                        w.prevent_default();
                        c.stop_propagation();
                    }))
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.move_file_info_record(&click_pin, RecordStep::Next, w, c)
                    })),
            )
            .when_some(edit.error, |body, error| {
                body.child(
                    div()
                        .id("property-error")
                        .role(Role::Alert)
                        .text_color(rgb(theme.danger))
                        .child(error),
                )
            })
            .child(self.file_info_footer(edit, state, theme, cx))
            .into_any_element()
    }

    pub(super) fn file_info_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let label = self.locale.label(Msg::FieldPath);
        if let Some((edit, state)) = self
            .property
            .as_ref()
            .and_then(|edit| Some((edit, edit.file_info.as_ref()?)))
            .filter(|(_, state)| state.pin.matches(&self.document_session, draft))
        {
            if state.record.is_some() {
                return Some(self.file_info_record_editor(edit, state, draft, theme, cx));
            }
            let vars = draft.document().variables();
            let mode = self.locale.label(if state.variable {
                Msg::FormVariable
            } else {
                Msg::FormValue
            });
            let mode_pin = state.pin.clone();
            let mode_key = mode_pin.clone();
            let mut body = div().flex().flex_col().gap_2().key_context("MessageEditor");
            if state.variable || next_choice(vars, None).is_some() {
                body = body.child(
                    button(theme, "file-info-path-mode")
                        .debug_selector(|| "file-info-path-mode".into())
                        .track_focus(&state.mode_focus)
                        .key_context("ActivateChoice")
                        .aria_label(format!("{label} · {mode}"))
                        .px_2()
                        .child(mode)
                        .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                            this.choose_file_info(&mode_key, false, w, c)
                        }))
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.choose_file_info(&mode_pin, false, w, c)
                        })),
                );
            }
            if !state.variable {
                body = body.child(edit.input.clone());
            } else {
                let selected = state.selected.as_ref().and_then(|id| {
                    let (path, _) = fields()?;
                    declared(vars, id, path)
                });
                let caption = selected.map_or_else(
                    || mode.to_owned(),
                    |v| format!("{} · {}", v.name, v.id.as_str()),
                );
                if next_choice(vars, state.selected.as_ref()).is_some() {
                    let choose_pin = state.pin.clone();
                    // Let the native button consume one press/release. The
                    // ActivateChoice key-down route could cycle past an ID.
                    body = body.child(
                        button(theme, "file-info-path-variable")
                            .debug_selector(|| "file-info-path-variable".into())
                            .track_focus(&state.variable_focus)
                            .aria_label(format!("{label} · {caption}"))
                            .px_2()
                            .child(caption)
                            .on_click(cx.listener(move |this, _, w, c| {
                                this.choose_file_info(&choose_pin, true, w, c)
                            })),
                    );
                } else {
                    body = body.child(
                        div()
                            .debug_selector(|| "file-info-path-incumbent".into())
                            .child(caption),
                    );
                }
            }
            return Some(
                body.when_some(edit.error, |body, error| {
                    body.child(
                        div()
                            .id("property-error")
                            .debug_selector(|| "property-error".into())
                            .role(Role::Alert)
                            .text_color(rgb(theme.danger))
                            .child(error),
                    )
                })
                .child(self.file_info_footer(edit, state, theme, cx))
                .into_any_element(),
            );
        }
        let pin = Pin::current(&self.document_session, draft)?;
        let edit_label = self.locale.label(Msg::FormEditBinding);
        let Node::Action { action, .. } = draft.selected_node()? else {
            return None;
        };
        let status = execution_status(action, self.locale);
        let (_, field) = fields()?;
        let variables = draft.document().variables();
        let current = declared(variables, &pin.output, field)?;
        let caption = format!(
            "{} · {} · {}",
            self.locale
                .label(Msg::Source("File Info destination", "Đích thông tin tệp")),
            current.name,
            current.id.as_str()
        );
        let record_open = pin.clone();
        let output = if step_record(variables, &pin.output, RecordStep::Next)
            .is_some_and(|next| next != &pin.output)
        {
            // The native button opens on release; a held key cannot also
            // activate the Record choice which takes focus inside the editor.
            button(theme, "edit-file-info-destination")
                .debug_selector(|| "edit-file-info-destination".into())
                .track_focus(&self.file_focus[1])
                .px_2()
                .aria_label(caption.clone())
                .child(div().min_w_0().truncate().child(caption))
                .on_click(cx.listener(move |this, _, w, c| {
                    this.begin_file_info(record_open.clone(), true, w, c)
                }))
                .into_any_element()
        } else {
            div()
                .id("file-info-destination-incumbent")
                .debug_selector(|| "file-info-destination-incumbent".into())
                .role(Role::Label)
                .aria_label(caption.clone())
                .child(caption)
                .into_any_element()
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::property_value(status, theme))
                .child(
                    button(theme, "edit-file-info-path")
                        .debug_selector(|| "edit-file-info-path".into())
                        .key_context("MessageValue")
                        .track_focus(&self.message_focus)
                        .px_2()
                        .aria_label(format!("{label} · {edit_label}"))
                        .child(edit_label)
                        .on_click(cx.listener(move |this, _, w, c| {
                            this.begin_file_info(pin.clone(), false, w, c)
                        })),
                )
                .child(output)
                .into_any_element(),
        )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    fn workflow(path: Value, second: bool) -> Value {
        let mut variables = vec![
            json!({"id":"path_in","name":"Same","type":"FilePath","scope":"input"}),
            json!({"id":"wrong_type","name":"Same","type":"Text","scope":"input"}),
            json!({"id":"wrong_scope","name":"Same","type":"FilePath","scope":"output"}),
            json!({"id":"record_out","name":"Record","type":"Record","scope":"output"}),
        ];
        if second {
            variables
                .push(json!({"id":"other_path","name":"Same","type":"FilePath","scope":"input"}));
        }
        json!({
            "schema_version":1,"workflow_id":"file_info_adoption","name":"File Info","revision":9,
            "variables":variables,"resources":[],"subflows":[],"layout":{"positions":{}},
            "body":[{"kind":"action","id":"inspect","action":"file.info","version":1,
                "inputs":{"path":path},"outputs":{"info":"record_out"}}]
        })
    }

    fn install(studio: &Entity<Studio>, cx: &mut gpui::VisualTestContext, wire: &Value) {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("expected authored File Info workflow")
        };
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("inspect").unwrap());
        studio.update_in(cx, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, c);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        cx.run_until_parked();
    }

    fn click(cx: &mut gpui::VisualTestContext, id: &'static str) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    }

    fn snapshot(studio: &Entity<Studio>, cx: &mut gpui::VisualTestContext) -> (Value, usize) {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                serde_json::from_slice(&draft.workflow_bytes()).unwrap(),
                draft.editor().undo_depth(),
            )
        })
    }

    fn activate_path_choice(cx: &mut gpui::VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    }

    fn check_saved_file_info_path_capacity_and_retry(
        app: &mut gpui::TestAppContext,
        locale: Locale,
        use_variable: bool,
    ) {
        use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

        app.update(|cx| {
            bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let literal =
            |value: &str| json!({"kind":"literal","value":{"type":"FilePath","value":value}});
        let reference = |id: &str| json!({"kind":"variable","id":id});
        let oversized_id = format!("path_{}", "x".repeat(80));
        let oversized_literal = "  inert/".to_owned() + &"x".repeat(70) + "/Đo\u{301}.txt  ";
        let fitting_literal = " đ ";
        let mut before_wire = workflow(literal("base"), true);
        let last = before_wire["variables"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap();
        assert_eq!(last["id"], "other_path");
        last["id"] = json!(oversized_id);
        // Fill the workflow budget with inert layout metadata. The editor
        // paints and stages only ordinary-length authored path data.
        before_wire["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
        let OpenedWorkflow::Editable(seed) =
            decode(&serde_json::to_vec(&before_wire).unwrap()).unwrap()
        else {
            panic!("capacity fixture must be an editable File Info workflow");
        };
        let mut before_wire: Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
        let compact_frame = serde_json::to_vec(&before_wire).unwrap().len();
        before_wire["layout"]["groups"][0]["name"] =
            json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));

        let mut over_cap = before_wire.clone();
        over_cap["revision"] = json!(10);
        over_cap["body"][0]["inputs"]["path"] = if use_variable {
            reference(&oversized_id)
        } else {
            literal(&oversized_literal)
        };
        assert!(
            serde_json::to_vec(&over_cap).unwrap().len() > MAX_WORKFLOW_BYTES,
            "even compact encoding must exceed the exact workflow budget"
        );
        drop(over_cap);
        install(&studio, cx, &before_wire);
        studio.update(cx, |s, update| {
            s.locale = locale;
            update.notify();
        });
        cx.run_until_parked();
        let live = |cx: &mut gpui::VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.editor().undo_depth(),
                )
            })
        };
        let before = live(cx);
        assert_eq!(before.0.len(), MAX_WORKFLOW_BYTES - 1);
        click(cx, "edit-file-info-path");
        if use_variable {
            click(cx, "file-info-path-mode");
            click(cx, "file-info-path-variable");
            click(cx, "file-info-path-variable");
        } else {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(&oversized_literal);
            cx.run_until_parked();
        }
        assert!(live(cx) == before, "staging must not mutate the workflow");
        click(cx, "apply-message");
        assert!(cx.debug_bounds("property-error").is_some());
        assert!(
            live(cx) == before,
            "capacity refusal must not publish or consume Undo"
        );
        cx.update(|w, context| {
            let edit = studio.read(context).property.as_ref().expect("retryable editor");
            let state = edit.file_info.as_ref().expect("File Info path");
            let expected = match locale {
                Locale::En => "This edit would exceed the workflow size limit. Remove some content and try again.",
                Locale::Vi => "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
            };
            assert_eq!(edit.error, Some(expected), "a valid oversized path is not an unavailable binding");
            if use_variable {
                assert!(state.variable_focus.is_focused(w));
                assert_eq!(state.selected.as_ref().unwrap().as_str(), oversized_id);
            } else {
                assert!(edit.input.focus_handle(context).is_focused(w));
                assert_eq!(edit.input.read(context).value(), oversized_literal);
            }
        });

        // Correct the same staged control without closing or repinning it.
        if use_variable {
            activate_path_choice(cx, "enter");
            studio.read_with(cx, |s, _| {
                let edit = s.property.as_ref().unwrap().file_info.as_ref().unwrap();
                assert_eq!(edit.selected.as_ref().unwrap().as_str(), "path_in");
            });
        } else {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(fitting_literal);
            cx.run_until_parked();
        }
        assert!(
            live(cx) == before,
            "correcting staging must not mutate the workflow"
        );
        click(cx, "apply-message");
        assert!(cx.debug_bounds("property-error").is_none());
        let after = live(cx);
        let mut exact = before_wire;
        exact["revision"] = json!(10);
        exact["body"][0]["inputs"]["path"] = if use_variable {
            reference("path_in")
        } else {
            literal(fitting_literal)
        };
        let saved: Value = serde_json::from_slice(&after.0).unwrap();
        assert!(
            saved == exact,
            "only the exact path and revision may change"
        );
        assert_eq!(after.2, before.2 + 1);
        assert_ne!(after.1, before.1);
        let OpenedWorkflow::Editable(reopened) = decode(&after.0).unwrap() else {
            panic!("the corrected authored path must reopen");
        };
        assert!(reopened.to_bytes().unwrap() == after.0);

        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let restored = live(cx);
        let mut original: Value = serde_json::from_slice(&before.0).unwrap();
        let actual: Value = serde_json::from_slice(&restored.0).unwrap();
        original["revision"] = json!(11);
        assert!(
            actual == original,
            "Undo must restore the untouched authored bindings"
        );
        assert_eq!(restored.1, before.1);
        assert_eq!(restored.2, before.2);
    }

    #[gpui::test]
    fn saved_file_info_path_capacity_literal_localizes_and_refocuses_for_retry(
        cx: &mut gpui::TestAppContext,
    ) {
        check_saved_file_info_path_capacity_and_retry(cx, Locale::En, false);
    }

    #[gpui::test]
    fn saved_file_info_path_capacity_reference_localizes_and_refocuses_for_retry(
        cx: &mut gpui::TestAppContext,
    ) {
        check_saved_file_info_path_capacity_and_retry(cx, Locale::Vi, true);
    }

    #[gpui::test]
    fn saved_file_info_path_reference_cycles_once_on_owned_key_release(
        app: &mut gpui::TestAppContext,
    ) {
        app.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let reference = |id: &str| json!({"kind":"variable","id":id});
        let mut wire = workflow(reference("path_in"), true);
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"last_path","name":"Same","type":"FilePath","scope":"input"}));
        install(&studio, cx, &wire);
        let before = snapshot(&studio, cx);
        let selected = |cx: &mut gpui::VisualTestContext, expected: &str| {
            cx.update(|window, app| {
                let form = studio
                    .read(app)
                    .property
                    .as_ref()
                    .unwrap()
                    .file_info
                    .as_ref()
                    .unwrap();
                assert!(form.variable && form.record.is_none());
                assert!(
                    form.variable_focus.is_rendered(window)
                        && form.variable_focus.is_focused(window)
                );
                assert_eq!(
                    form.selected.as_ref().unwrap().as_str(),
                    expected,
                    "staged FilePath Workflow Input ID"
                );
            });
        };
        for key in ["enter", "space"] {
            click(cx, "edit-file-info-path");
            selected(cx, "path_in");
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            for is_held in [false, true, true] {
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                cx.run_until_parked();
                selected(cx, "path_in");
                assert_eq!(snapshot(&studio, cx), before);
            }
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            cx.run_until_parked();
            selected(cx, "other_path");
            assert_eq!(snapshot(&studio, cx), before);
            if key == "enter" {
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                assert!(cx.debug_bounds("file-info-path-variable").is_none());
                assert_eq!(snapshot(&studio, cx), before);
            }
        }

        click(cx, "apply-message");
        let mut after = before.0.clone();
        after["revision"] = json!(10);
        after["body"][0]["inputs"]["path"] = reference("other_path");
        assert_eq!(snapshot(&studio, cx), (after.clone(), before.1 + 1));
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut restored = before.0;
        restored["revision"] = json!(11);
        assert_eq!(snapshot(&studio, cx), (restored, before.1));

        // Reopen only the synthetic authored workflow bytes; no operand access.
        install(&studio, cx, &after);
        click(cx, "edit-file-info-path");
        selected(cx, "other_path");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (after, 0));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }

    #[gpui::test]
    fn singleton_and_distinct_stable_ids_use_one_editor_transaction(cx: &mut gpui::TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let wire = workflow(
            json!({"kind":"literal","value":{"type":"FilePath","value":"  inert/Đo\u{301}/0007.txt  "}}),
            false,
        );
        install(&studio, cx, &wire);
        let before = snapshot(&studio, cx);
        click(cx, "edit-file-info-path");
        click(cx, "file-info-path-mode");
        click(cx, "apply-message");
        assert_eq!(snapshot(&studio, cx), before);
        assert!(cx.debug_bounds("property-error").is_some());
        click(cx, "file-info-path-variable");
        assert!(cx.debug_bounds("file-info-path-variable").is_none());
        assert!(cx.debug_bounds("file-info-path-incumbent").is_some());
        click(cx, "apply-message");
        let (wire, depth) = snapshot(&studio, cx);
        assert_eq!(depth, before.1 + 1);
        assert_eq!(wire["revision"], 10);
        assert_eq!(
            wire["body"][0]["inputs"]["path"],
            json!({"kind":"variable","id":"path_in"})
        );
        assert_eq!(wire["body"][0]["outputs"], before.0["body"][0]["outputs"]);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        assert_eq!(undone["body"], before.0["body"]);
        assert_eq!(depth, before.1);

        let wire = workflow(json!({"kind":"variable","id":"path_in"}), true);
        install(&studio, cx, &wire);
        click(cx, "edit-file-info-path");
        click(cx, "file-info-path-variable");
        click(cx, "apply-message");
        let (wire, depth) = snapshot(&studio, cx);
        assert_eq!(
            wire["body"][0]["inputs"]["path"],
            json!({"kind":"variable","id":"other_path"})
        );
        assert_eq!(depth, 1);
    }

    #[gpui::test]
    fn saved_file_info_path_keyboard_reaches_modes_and_applies_only_exact_choice(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let wire = workflow(
            json!({"kind":"literal","value":{"type":"FilePath","value":"  inert/Đo\u{301}/0007.txt  "}}),
            true,
        );
        install(&studio, cx, &wire);

        let key = |cx: &mut gpui::VisualTestContext, key: &str| {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
        };
        let focus = |cx: &mut gpui::VisualTestContext, which: &str| {
            cx.update(|w, app| {
                let edit = studio
                    .read(app)
                    .property
                    .as_ref()
                    .expect("File Info editor");
                let state = edit.file_info.as_ref().expect("FilePath editor");
                let focused = match which {
                    "mode" => state.mode_focus.clone(),
                    "choice" => state.variable_focus.clone(),
                    "literal" => edit.input.focus_handle(app),
                    "cancel" => edit.cancel.clone(),
                    "apply" => edit.apply.clone(),
                    _ => unreachable!(),
                };
                assert!(focused.is_rendered(w), "{which} must be mounted");
                assert!(focused.is_focused(w), "Tab must reach the {which} control");
            });
        };
        let selected = |cx: &mut gpui::VisualTestContext| {
            studio.read_with(cx, |s, _| {
                s.property
                    .as_ref()
                    .unwrap()
                    .file_info
                    .as_ref()
                    .unwrap()
                    .selected
                    .clone()
            })
        };
        let to_reference = |cx: &mut gpui::VisualTestContext| {
            click(cx, "edit-file-info-path");
            focus(cx, "literal");
            key(cx, "shift-tab");
            focus(cx, "mode");
            key(cx, "enter");
            assert!(cx.debug_bounds("file-info-path-variable").is_some());
            key(cx, "tab");
            focus(cx, "choice");
            activate_path_choice(cx, "enter");
            assert_eq!(selected(cx), Some(Id::new("path_in").unwrap()));
            activate_path_choice(cx, "enter");
            assert_eq!(selected(cx), Some(Id::new("other_path").unwrap()));
        };
        let before = snapshot(&studio, cx);
        to_reference(cx);
        assert_eq!(snapshot(&studio, cx), before);
        key(cx, "escape");
        assert_eq!(snapshot(&studio, cx), before);
        assert!(cx.debug_bounds("edit-file-info-path").is_some());

        to_reference(cx);
        key(cx, "tab");
        focus(cx, "cancel");
        key(cx, "tab");
        focus(cx, "apply");
        key(cx, "enter");
        let (reference, count) = snapshot(&studio, cx);
        let mut expected = before.0.clone();
        expected["revision"] = json!(10);
        expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"other_path"});
        assert_eq!(reference, expected);
        assert_eq!(count, before.1 + 1);
        key(cx, "ctrl-z");
        let undone = snapshot(&studio, cx);
        assert_eq!(undone.0["body"], before.0["body"]);
        assert_eq!(undone.1, before.1);

        install(&studio, cx, &reference);
        click(cx, "edit-file-info-path");
        focus(cx, "choice");
        assert_eq!(selected(cx), Some(Id::new("other_path").unwrap()));
        key(cx, "shift-tab");
        focus(cx, "mode");
        key(cx, "enter");
        assert!(cx.debug_bounds("file-info-path-variable").is_none());
        key(cx, "tab");
        focus(cx, "literal");
        let replacement = "  inert/Đo\u{301}/0008.txt  ";
        cx.simulate_input(replacement);
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (reference.clone(), 0));
        key(cx, "tab");
        focus(cx, "cancel");
        key(cx, "tab");
        focus(cx, "apply");
        key(cx, "enter");
        let (literal, count) = snapshot(&studio, cx);
        expected["revision"] = json!(11);
        expected["body"][0]["inputs"]["path"] =
            json!({"kind":"literal","value":{"type":"FilePath","value":replacement}});
        assert_eq!(literal, expected);
        assert_eq!(count, 1);
        key(cx, "ctrl-z");
        assert_eq!(snapshot(&studio, cx).0["body"], reference["body"]);

        install(&studio, cx, &literal);
        click(cx, "edit-file-info-path");
        focus(cx, "literal");
        studio.read_with(cx, |s, app| {
            assert_eq!(
                s.property.as_ref().unwrap().input.read(app).value(),
                replacement
            );
        });
        key(cx, "escape");
        assert_eq!(snapshot(&studio, cx), (literal, 0));
    }

    #[gpui::test]
    fn blank_and_retired_choice_refuse_without_losing_escape(cx: &mut gpui::TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let wire = workflow(
            json!({"kind":"literal","value":{"type":"FilePath","value":" \t\u{2003} "}}),
            false,
        );
        install(&studio, cx, &wire);
        let before = snapshot(&studio, cx);
        click(cx, "edit-file-info-path");
        let retired = studio.read_with(cx, |s, _| {
            s.property
                .as_ref()
                .unwrap()
                .file_info
                .as_ref()
                .unwrap()
                .pin
                .clone()
        });
        click(cx, "apply-message");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, "edit-file-info-path");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("   ");
        click(cx, "apply-message");
        assert!(cx.debug_bounds("property-error").is_some());
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("edit-file-info-path").is_some());

        install(&studio, cx, &wire); // same IDs/revision but a different document session
        studio.update_in(cx, |s, w, c| s.begin_file_info(retired, false, w, c));
        cx.run_until_parked();
        assert!(cx.debug_bounds("edit-file-info-path").is_some());
        click(cx, "edit-file-info-path");
        click(cx, "file-info-path-mode");
        studio.update_in(cx, |s, _w, c| {
            let state = s.property.as_mut().unwrap().file_info.as_mut().unwrap();
            state.selected = Some(Id::new("retired").unwrap());
            c.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("file-info-path-variable").is_none());
        click(cx, "apply-message");
        assert!(cx.debug_bounds("property-error").is_some());
        cx.update(|w, app| {
            let state = studio
                .read(app)
                .property
                .as_ref()
                .unwrap()
                .file_info
                .as_ref()
                .unwrap();
            assert!(!state.variable_focus.is_rendered(w));
            assert!(state.mode_focus.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.property.is_none());
            assert!(s.message_focus.is_focused(w));
        });
    }

    #[gpui::test]
    fn saved_file_info_record_opener_releases_once_and_refuses_retired_document(
        app: &mut gpui::TestAppContext,
    ) {
        app.update(|cx| {
            bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1320.), px(820.)));
        let mut wire = workflow(json!({"kind":"variable","id":"path_in"}), false);
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"alternate","name":"Record","type":"Record","scope":"local"}),
            json!({"id":"record_input","name":"Record","type":"Record","scope":"input"}),
        ]);
        install(&studio, cx, &wire);
        let before = snapshot(&studio, cx);
        let focus_opener = |cx: &mut gpui::VisualTestContext| {
            studio.update_in(cx, |s, w, c| {
                let target = s.file_focus[1].clone();
                assert!(target.is_rendered(w));
                w.focus(&target, c);
            });
            cx.run_until_parked();
        };
        let open_on_release = |cx: &mut gpui::VisualTestContext, key: &'static str| {
            focus_opener(cx);
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            for is_held in [false, true, true] {
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                cx.run_until_parked();
                assert!(
                    studio.read_with(cx, |s, _| s.property.is_none()),
                    "{key}: pressing/holding the saved Record opener cannot open or alter the chooser"
                );
                assert_eq!(snapshot(&studio, cx), before);
            }
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            cx.run_until_parked();
            assert!(cx.debug_bounds("file-info-destination-choice").is_some());
            cx.update(|w, app| {
                let s = studio.read(app);
                let state = s.property.as_ref().unwrap().file_info.as_ref().unwrap();
                assert_eq!(state.record.as_ref().unwrap().as_str(), "record_out");
                assert!(state.variable_focus.is_focused(w));
            });
            assert_eq!(snapshot(&studio, cx), before);
        };

        let activate_chooser = |cx: &mut gpui::VisualTestContext| {
            let keystroke = gpui::Keystroke::parse("space").unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            cx.run_until_parked();
        };
        open_on_release(cx, "space");
        let retired = studio.read_with(cx, |s, _| {
            s.property
                .as_ref()
                .unwrap()
                .file_info
                .as_ref()
                .unwrap()
                .pin
                .clone()
        });
        activate_chooser(cx);
        studio.read_with(cx, |s, _| {
            let state = s.property.as_ref().unwrap().file_info.as_ref().unwrap();
            assert_eq!(state.record.as_ref().unwrap().as_str(), "alternate");
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("file-info-destination-choice").is_none());
        cx.update(|w, app| assert!(studio.read(app).file_focus[1].is_focused(w)));
        assert_eq!(snapshot(&studio, cx), before);

        // Same persisted workflow/step/revision after replacing the document.
        // Replaying the previous painted opener's pin must not target this session.
        install(&studio, cx, &wire);
        studio.update_in(cx, |s, w, c| s.begin_file_info(retired, true, w, c));
        cx.run_until_parked();
        assert!(cx.debug_bounds("edit-file-info-destination").is_some());
        assert!(studio.read_with(cx, |s, _| s.property.is_none()));
        assert_eq!(snapshot(&studio, cx), before);

        open_on_release(cx, "enter");
        activate_chooser(cx);
        click(cx, "apply-message");
        let mut expected = before.0.clone();
        expected["revision"] = json!(10);
        expected["body"][0]["outputs"]["info"] = json!("alternate");
        let saved = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        assert_eq!(snapshot(&studio, cx), (expected, 1));
        let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
            panic!("the selected Record destination must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut original = before.0.clone();
        original["revision"] = json!(11);
        assert_eq!(snapshot(&studio, cx), (original, 0));
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_file_info_keyboard_selects_exact_record_before_explicit_apply(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{VisualTestContext, px, size};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    let wire = json!({
        "schema_version":1,"workflow_id":"file_record_keyboard","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"never_in","name":"Result","type":"Record","scope":"input"},
            {"id":"first","name":"Result","type":"Record","scope":"local"},
            {"id":"never_text","name":"Result","type":"Text","scope":"output"},
            {"id":"mid","name":"Result","type":"Record","scope":"output"},
            {"id":"last","name":"Result","type":"Record","scope":"local"},
            {"id":"path_id","name":"Result","type":"FilePath","scope":"input"}
        ],
        "body":[{"kind":"action","id":"inspect","action":"file.info","version":1,
            "inputs":{"path":{"kind":"variable","id":"path_id"}},"outputs":{"info":"first"}}]
    });
    let mount = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("expected an editable File Info fixture")
        };
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("inspect").unwrap());
        studio.update_in(cx, |s, w, app| {
            s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, app);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, app);
            }
        });
        cx.run_until_parked();
    };
    let click = |cx: &mut VisualTestContext, selector| {
        let bounds = cx
            .debug_bounds(selector)
            .expect("mounted File Info control");
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            s.property
                .as_ref()
                .unwrap()
                .file_info
                .as_ref()
                .unwrap()
                .record
                .clone()
        })
    };
    let snapshot = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().undo_depth())
        })
    };

    mount(cx, &serde_json::to_vec(&wire).unwrap());
    let before = snapshot(cx);
    click(cx, "edit-file-info-destination");
    assert!(cx.debug_bounds("file-info-destination-choice").is_some());
    assert_eq!(selected(cx), Some(Id::new("first").unwrap()));
    for is_held in [false, true, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert_eq!(selected(cx), Some(Id::new("first").unwrap()));
        assert_eq!(snapshot(cx), before);
    }
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
    });
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(Id::new("mid").unwrap()));
    assert_eq!(snapshot(cx), before);
    cx.simulate_keystrokes("home");
    for (key, id) in [
        ("up", "last"),
        ("home", "first"),
        ("down", "mid"),
        ("end", "last"),
        ("down", "first"),
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert_eq!(selected(cx), Some(Id::new(id).unwrap()), "after {key}");
        assert_eq!(snapshot(cx), before);
    }
    cx.simulate_keystrokes("end escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("file-info-destination-choice").is_none());
    assert_eq!(snapshot(cx), before);
    click(cx, "edit-file-info-destination");
    assert_eq!(selected(cx), Some(Id::new("first").unwrap()));
    cx.simulate_keystrokes("end tab tab space");
    cx.run_until_parked();
    assert!(cx.debug_bounds("file-info-destination-choice").is_none());
    let after = snapshot(cx);
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["info"] = json!("last");
    assert_eq!(serde_json::from_slice::<Value>(&after.0).unwrap(), expected);
    assert_eq!(after.1, before.1 + 1);

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undo = snapshot(cx);
    let old: Value = serde_json::from_slice(&before.0).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&undo.0).unwrap()["body"],
        old["body"]
    );
    assert_eq!(undo.1, before.1);
    mount(cx, &after.0);
    click(cx, "edit-file-info-destination");
    assert_eq!(selected(cx), Some(Id::new("last").unwrap()));
    cx.simulate_keystrokes("home escape");
    cx.run_until_parked();
    assert_eq!(snapshot(cx), (after.0, 0));

    let mut singleton = wire.clone();
    singleton["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| variable["id"] != "mid" && variable["id"] != "last");
    mount(cx, &serde_json::to_vec(&singleton).unwrap());
    assert!(cx.debug_bounds("file-info-destination-incumbent").is_some());
    assert!(cx.debug_bounds("edit-file-info-destination").is_none());
    assert!(cx.debug_bounds("edit-file-info-path").is_some());
}
