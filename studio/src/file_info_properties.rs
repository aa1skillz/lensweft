//! Imported File Info authoring only. The path is inert data, never a file handle.
use super::*;
use lensweft_catalog::{Choices, Effect, Field, FieldType};
use lensweft_editor::{Binding, Change, Input, Variable};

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
    mode_focus: FocusHandle,
    variable_focus: FocusHandle,
}

impl Edit {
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
        self.begin_file_info(pin, window, cx);
        true
    }

    fn begin_file_info(&mut self, pin: Rc<Pin>, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked(cx)
            || !self.show_panel(Panel::Properties, window)
            || !self
                .document
                .editable()
                .is_some_and(|draft| pin.matches(&self.document_session, draft))
        {
            return;
        }
        let (value, selected) = match &pin.original {
            Input::FilePath(value) => (value.as_str(), None),
            Input::Variable(id) => ("", Some(id.clone())),
            _ => return,
        };
        let label = self.locale.label(Msg::FieldPath);
        let input = cx.new(|cx| TextInput::multiline(self.theme(), value, label, label, cx));
        let variable = selected.is_some();
        let state = Edit {
            pin: pin.clone(),
            variable,
            selected,
            mode_focus: cx.focus_handle().tab_stop(true),
            variable_focus: cx.focus_handle().tab_stop(true),
        };
        self.cancel_resize();
        self.cancel_navigation();
        cx.stop_active_drag(window);
        let focus = if variable {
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
        if edit.input.read(cx).is_composing() {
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
        if apply {
            let draft = self.document.editable_mut().expect("checked");
            let Some(value) =
                state.staged(edit.input.read(cx).value(), draft.document().variables())
            else {
                edit.error = Some(self.locale.label(Msg::BindingUnavailable));
                let input = edit.input.focus_handle(cx);
                let focus = if !state.variable && input.is_rendered(window) {
                    &input
                } else if state.variable && state.variable_focus.is_rendered(window) {
                    &state.variable_focus
                } else if state.mode_focus.is_rendered(window) {
                    &state.mode_focus
                } else {
                    &edit.cancel
                };
                window.focus(focus, cx);
                cx.notify();
                return;
            };
            if value != state.pin.original {
                let (path, _) = fields().expect("current pin already proved descriptor");
                match draft.set_binding(
                    &state.pin.target,
                    Binding::Field {
                        action: ACTION.0.into(),
                        version: ACTION.1,
                        change: Change::Input {
                            key: path.key.into(),
                            value: Some(value),
                        },
                    },
                ) {
                    Ok(true) => self.set_notice(Msg::ActionUpdated, false),
                    Ok(false) => {}
                    Err(_) => {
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
            &self.message_focus
        } else {
            &self.properties_trigger
        };
        window.focus(focus, cx);
        cx.notify();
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
                    let choose_key = choose_pin.clone();
                    body = body.child(
                        button(theme, "file-info-path-variable")
                            .debug_selector(|| "file-info-path-variable".into())
                            .track_focus(&state.variable_focus)
                            .key_context("ActivateChoice")
                            .aria_label(format!("{label} · {caption}"))
                            .px_2()
                            .child(caption)
                            .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| {
                                this.choose_file_info(&choose_key, true, w, c)
                            }))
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
            let cancel_pin = state.pin.clone();
            let apply_pin = state.pin.clone();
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
                .child(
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
                        ),
                )
                .into_any_element(),
            );
        }
        let pin = Pin::current(&self.document_session, draft)?;
        let edit_label = self.locale.label(Msg::FormEditBinding);
        let Node::Action { action, .. } = draft.selected_node()? else {
            return None;
        };
        let status = execution_status(action, self.locale);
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
                            this.begin_file_info(pin.clone(), w, c)
                        })),
                )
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
        studio.update_in(cx, |s, w, c| s.begin_file_info(retired, w, c));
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
}
