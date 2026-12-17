//! Local staging UI for the already-authored Extract JSON v1 input literal.
//! Never used to choose an action, bind a path/output, run, or grant access.
use super::*;
use crate::code_editor::{CodeDraft, Language, Request, Source};
use gpui::{Modifiers, MouseDownEvent};
use lensweft_editor::workflow::JsonError;

struct Paint {
    pin: DraftPin,
    target: BindingTarget,
    node: Id,
    output: Id,
}

pub(super) struct Edit {
    origin: Paint,
    visit: Rc<()>,
    draft: CodeDraft,
    cancel: FocusHandle,
    apply: FocusHandle,
    cancel_on_release: bool,
    error: Option<String>,
}

impl Paint {
    fn project(studio: &Studio, draft: &Draft) -> Option<Self> {
        let selected =
            typed_json_binding::selected(draft.selected_node()?, draft.document().variables())?;
        Some(Self {
            pin: DraftPin::current(studio)?,
            target: draft.binding_target()?,
            node: draft.selected.clone()?,
            output: selected.output.clone(),
        })
    }

    fn matches(&self, studio: &Studio) -> bool {
        self.pin.matches(studio)
            && studio.document.editable().is_some_and(|draft| {
                draft.binding_target().as_ref() == Some(&self.target)
                    && draft
                        .selected_node()
                        .and_then(|node| {
                            typed_json_binding::selected(node, draft.document().variables())
                        })
                        .is_some_and(|selected| selected.output == &self.output)
            })
    }
}

impl Studio {
    pub(super) fn typed_json_property_ready(&self, cx: &App) -> bool {
        ui::studio_kit_ready(cx)
            && self.document.editable().is_some_and(|draft| {
                draft
                    .selected_node()
                    .and_then(|node| {
                        typed_json_binding::selected(node, draft.document().variables())
                    })
                    .is_some()
            })
    }

    pub(super) fn typed_json_property(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = self
            .locale
            .label(Msg::Source("Edit JSON literal", "Sửa giá trị JSON"));
        let caption = self.locale.label(Msg::Source(
            "JSON input · Literal",
            "Đầu vào JSON · Giá trị trực tiếp",
        ));
        let content = if let Some(origin) =
            Paint::project(self, draft).filter(|_| ui::studio_kit_ready(cx))
        {
            // The painted button identity must retire on a different document,
            // revision or node even when a new input occupies identical bounds.
            let id = format!(
                "edit-typed-json-{:p}-{}-{}",
                Rc::as_ptr(&origin.pin.session),
                draft.document().revision(),
                origin.node.as_str()
            );
            let origin = Rc::new(origin);
            let pressed = origin.clone();
            button(theme, id)
                .debug_selector(|| "edit-typed-json-literal".into())
                .track_focus(&self.typed_json_focus)
                .aria_label(label)
                .px_2()
                .child(label)
                .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, w, c| {
                    if event.button == MouseButton::Left
                        && !this.can_begin_typed_json(&pressed, w, c)
                    {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }))
                .on_click(cx.listener(move |this, click, w, c| {
                    if let gpui::ClickEvent::Keyboard(key) = click
                        && (key.bounds.size.width <= px(0.) || key.bounds.size.height <= px(0.))
                    {
                        return;
                    }
                    this.begin_typed_json(&origin, w, c);
                }))
                .into_any_element()
        } else {
            div()
                .whitespace_normal()
                .child(self.locale.label(Msg::Source(
                    "JSON editor is unavailable in this session.",
                    "Trình sửa JSON không khả dụng trong phiên này.",
                )))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .child(div().text_color(rgb(theme.muted)).child(caption))
            .child(content)
            .into_any_element()
    }

    fn can_begin_typed_json(&self, origin: &Paint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.debugger.is_none()
            && self.show_panel(Panel::Properties, w)
            && self.typed_json_focus.is_rendered(w)
            && ui::studio_kit_ready(c)
            && origin.matches(self)
    }

    fn begin_typed_json(&mut self, origin: &Paint, w: &mut Window, c: &mut Context<Self>) {
        if !self.can_begin_typed_json(origin, w, c) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(value) = draft
            .selected_node()
            .and_then(|node| typed_json_binding::selected(node, draft.document().variables()))
        else {
            return;
        };
        // The existing workflow codec stores the value, not source formatting.
        // Its serializer retains numeric spelling through arbitrary_precision.
        let Ok(text) = serde_json::to_string(value.literal.as_value()) else {
            return;
        };
        let Some(origin) = Paint::project(self, draft) else {
            return;
        };
        let buffer = match CodeDraft::open(&Source::Code(Language::Json, text), w, c) {
            Ok(buffer) => buffer,
            Err(_) => {
                self.set_notice(Msg::CodeLimit, true);
                c.notify();
                return;
            }
        };
        self.cancel_navigation();
        self.cancel_resize();
        c.stop_active_drag(w);
        let cancel = c.focus_handle().tab_stop(true);
        let apply = c.focus_handle().tab_stop(true);
        buffer.focus(w, c);
        self.typed_json_edit = Some(Edit {
            origin,
            visit: Rc::new(()),
            draft: buffer,
            cancel,
            apply,
            cancel_on_release: false,
            error: None,
        });
        c.notify();
    }

    fn close_typed_json(&mut self, visit: &Rc<()>, w: &mut Window, c: &mut Context<Self>) {
        if !self
            .typed_json_edit
            .as_ref()
            .is_some_and(|edit| Rc::ptr_eq(&edit.visit, visit))
        {
            return;
        }
        let Some(edit) = self.typed_json_edit.take() else {
            return;
        };
        let exact_origin = !self.file_busy
            && self.show_panel(Panel::Properties, w)
            && self.typed_json_property_ready(c)
            && self.document.editable().is_some_and(|draft| {
                Rc::ptr_eq(&edit.origin.pin.session, &self.document_session)
                    && draft.selected_node().and_then(|node| {
                        typed_json_binding::selected(node, draft.document().variables())
                    }).is_some_and(|selected| selected.output == &edit.origin.output)
                    // BindingTarget includes revision: a successful Apply
                    // advances it, but the same selected node still owns focus.
                    && draft.selected.as_ref() == Some(&edit.origin.node)
            });
        if exact_origin {
            w.focus(&self.typed_json_focus, c);
            let focus = self.typed_json_focus.clone();
            c.on_next_frame(w, move |_, w, c| {
                c.on_next_frame(w, move |this, w, c| {
                    if this.typed_json_edit.is_none()
                        && focus.is_focused(w)
                        && !focus.is_rendered(w)
                    {
                        w.focus(&this.properties_trigger, c);
                    }
                });
            });
        } else {
            w.focus(&self.properties_trigger, c);
        }
        c.notify();
    }

    fn typed_json_request(
        &mut self,
        visit: &Rc<()>,
        request: Request,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(edit) = self
            .typed_json_edit
            .as_ref()
            .filter(|edit| Rc::ptr_eq(&edit.visit, visit))
        else {
            return;
        };
        if self.file_busy || edit.draft.composing(c) {
            return;
        }
        if matches!(request, Request::Cancel) {
            // Kit's Escape action fires on key down. Only release may hand
            // focus back, even if this draft became stale while editing.
            self.typed_json_edit
                .as_mut()
                .expect("current typed edit")
                .cancel_on_release = true;
            return;
        }
        if edit.cancel_on_release {
            return;
        }
        if !edit.origin.matches(self) {
            self.set_notice(Msg::FormStale, true);
            self.close_typed_json(visit, w, c);
            return;
        }
        match request {
            Request::Cancel => unreachable!("handled above"),
            Request::Rejected(problem) => {
                let message = problem.message(self.locale);
                self.typed_json_edit
                    .as_mut()
                    .expect("current typed edit")
                    .error = Some(message);
                c.notify();
            }
            Request::Apply => {
                let text = match edit.draft.apply(c) {
                    Ok(Source::Code(Language::Json, text)) => text,
                    Ok(_) => return,
                    Err(problem) => {
                        let message = problem.message(self.locale);
                        edit.draft.focus_problem(problem, w, c);
                        self.typed_json_edit
                            .as_mut()
                            .expect("current typed edit")
                            .error = Some(message);
                        c.notify();
                        return;
                    }
                };
                let binding = match typed_json_binding::change(&text) {
                    Ok(binding) => binding,
                    Err(problem) => {
                        let message = self
                            .locale
                            .label(match problem {
                                JsonError::TooLarge => Msg::CodeLimit,
                                JsonError::TooDeep => Msg::Source(
                                    "JSON exceeds the allowed nesting depth.",
                                    "JSON vượt quá độ sâu lồng nhau cho phép.",
                                ),
                                JsonError::Invalid => Msg::Source(
                                    "Use valid JSON with unique object keys.",
                                    "Dùng JSON hợp lệ với các khóa không trùng lặp.",
                                ),
                            })
                            .to_owned();
                        edit.draft.focus(w, c);
                        self.typed_json_edit
                            .as_mut()
                            .expect("current typed edit")
                            .error = Some(message);
                        c.notify();
                        return;
                    }
                };
                let target = edit.origin.target.clone();
                match self
                    .document
                    .editable_mut()
                    .expect("checked Draft target")
                    .set_binding(&target, binding)
                {
                    Ok(changed) => {
                        if changed {
                            self.set_notice(Msg::ActionUpdated, false);
                        }
                        self.close_typed_json(visit, w, c);
                    }
                    Err(_) => {
                        let message = self.locale.label(Msg::Source(
                            "This value could not be saved in the workflow. Check its size or cancel.",
                            "Không lưu được giá trị này vào quy trình. Kiểm tra kích thước hoặc hủy.",
                        )).to_owned();
                        let edit = self.typed_json_edit.as_mut().expect("current typed edit");
                        edit.error = Some(message);
                        edit.draft.focus(w, c);
                        c.notify();
                    }
                }
            }
        }
    }

    pub(super) fn typed_json_modal(
        &self,
        edit: &Edit,
        w: &Window,
        c: &Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let locale = self.locale;
        let title = locale.label(Msg::Source("Edit JSON literal", "Sửa giá trị JSON"));
        let cancel = locale.label(Msg::Cancel);
        let apply = locale.label(Msg::Apply);
        let visit = edit.visit.clone();
        let keyboard = visit.clone();
        let release = visit.clone();
        let cancel_visit = visit.clone();
        let apply_visit = visit.clone();
        let host = c.weak_entity();
        let editor_height = (f32::from(w.viewport_size().height) - 150.).clamp(86., 450.);
        let body = edit
            .draft
            .view(locale, editor_height, move |request, w, c| {
                if let Some(host) = host.upgrade() {
                    host.update(c, |s, c| s.typed_json_request(&visit, *request, w, c));
                }
            });
        div().size_full().occlude().flex().items_center().justify_center().p_2()
            .bg(rgb(theme.canvas)).text_color(rgb(theme.ink)).font_family(adaptive::FAMILY)
            .on_mouse_down(MouseButton::Left, |_, w, c| {
                w.prevent_default();
                c.stop_propagation();
            })
            .child(
                div().id("typed-json-editor").debug_selector(|| "typed-json-editor".into())
                    .key_context("LensweftKit").role(Role::Dialog).aria_label(title)
                    .w(px(640.)).max_w_full().max_h_full().min_h_0()
                    .flex().flex_col().gap_2().p_2().bg(rgb(theme.workspace))
                    .border_1().border_color(rgb(theme.control_outline)).rounded(px(metrics::DIALOG_RADIUS))
                    .capture_key_down(c.listener(move |this, event: &KeyDownEvent, w, c| {
                        let Some(edit) = this.typed_json_edit.as_ref().filter(|edit| Rc::ptr_eq(&edit.visit, &keyboard))
                        else { return };
                        if edit.draft.composing(c) { return; }
                        let key = &event.keystroke;
                        if key.key == "tab" && matches!(key.modifiers, m if m == Modifiers::default() || m == Modifiers::shift()) {
                            let handles = [edit.draft.focus_handle(c), edit.cancel.clone(), edit.apply.clone()];
                            let Some(index) = handles.iter().position(|handle| handle.is_focused(w)) else { return };
                            let next = if key.modifiers.shift { (index + 2) % handles.len() } else { (index + 1) % handles.len() };
                            w.focus(&handles[next], c);
                        } else if key.key == "escape" && key.modifiers == Modifiers::default()
                            && (edit.cancel.is_focused(w) || edit.apply.is_focused(w))
                        {
                            if !event.is_held {
                                this.typed_json_edit.as_mut().expect("current typed edit").cancel_on_release = true;
                            }
                        } else {
                            return;
                        }
                        w.prevent_default();
                        c.stop_propagation();
                    }))
                    .on_key_up(c.listener(move |this, event: &gpui::KeyUpEvent, w, c| {
                        if event.keystroke.key == "escape" && event.keystroke.modifiers == Modifiers::default()
                            && this.typed_json_edit.as_ref().is_some_and(|edit|
                                Rc::ptr_eq(&edit.visit, &release) && edit.cancel_on_release && !edit.draft.composing(c))
                        {
                            this.close_typed_json(&release, w, c);
                            c.stop_propagation();
                        }
                    }))
                    .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().flex_1().min_h_0().h(px(editor_height)).overflow_hidden().child(body))
                    .when_some(edit.error.clone(), |modal, error| {
                        modal.child(div().id("typed-json-error").debug_selector(|| "typed-json-error".into())
                            .role(Role::Alert).aria_label(error.clone()).flex_none().whitespace_normal()
                            .text_color(rgb(theme.danger)).child(error))
                    })
                    .child(div().flex().flex_none().flex_wrap().justify_end().gap_2()
                        .child(button(theme, &edit.cancel).track_focus(&edit.cancel).aria_label(cancel).px_2().child(cancel)
                            .debug_selector(|| "typed-json-cancel".into())
                            .on_click(c.listener(move |this, _, w, c| {
                                if this.typed_json_edit.as_ref().is_some_and(|edit| !edit.draft.composing(c)) {
                                    this.close_typed_json(&cancel_visit, w, c);
                                }
                            })))
                        .child(button(theme, &edit.apply).track_focus(&edit.apply).aria_label(apply).px_2().child(apply)
                            .debug_selector(|| "typed-json-apply".into())
                            .on_click(c.listener(move |this, _, w, c| this.typed_json_request(&apply_visit, Request::Apply, w, c))))),
            )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "typed_json_editor_test.rs"]
mod tests;
