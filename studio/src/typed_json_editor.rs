//! Local staging UI for an existing Extract JSON v1 literal and opaque Text path.
//! Never used to choose an action or output, run, or grant resource access.
use super::*;
use crate::code_editor::{CodeDraft, Language, Request, Source};
use gpui::{Modifiers, MouseDownEvent};
use lensweft_editor::workflow::DraftEditError;

#[derive(Clone, Copy)]
enum EditKind {
    Json,
    Path,
}

impl EditKind {
    fn title(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Json => Msg::Source("Edit JSON literal", "Sửa giá trị JSON"),
            Self::Path => Msg::Source("Edit JSON path", "Sửa đường dẫn JSON"),
        })
    }

    fn focus(self, studio: &Studio) -> &FocusHandle {
        match self {
            Self::Json => &studio.typed_json_focus,
            Self::Path => &studio.typed_json_path_focus,
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::Json => "edit-typed-json-literal",
            Self::Path => "edit-extract-json-path",
        }
    }

    fn button_id(self, origin: &Paint) -> String {
        match self {
            Self::Json => format!(
                "edit-typed-json-{:p}-{}-{}",
                Rc::as_ptr(&origin.pin.session),
                origin.pin.revision,
                origin.node.as_str()
            ),
            Self::Path => format!(
                "edit-extract-json-path-{:p}-{}-{:?}-{}",
                Rc::as_ptr(&origin.pin.session),
                origin.pin.revision,
                origin.pin.orientation,
                origin.node.as_str()
            ),
        }
    }
}

enum EditDraft {
    Json(CodeDraft),
    Path(gpui::Entity<TextInput>),
}

impl EditDraft {
    fn kind(&self) -> EditKind {
        match self {
            Self::Json(_) => EditKind::Json,
            Self::Path(_) => EditKind::Path,
        }
    }

    fn composing(&self, cx: &App) -> bool {
        match self {
            Self::Json(draft) => draft.composing(cx),
            Self::Path(field) => field.read(cx).is_composing(),
        }
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Json(draft) => draft.focus_handle(cx),
            Self::Path(field) => field.focus_handle(cx),
        }
    }

    fn focus(&self, w: &mut Window, cx: &mut Context<Studio>) {
        w.focus(&self.focus_handle(cx), cx);
    }
}

struct Paint {
    pin: DraftPin,
    target: BindingTarget,
    node: Id,
    output: Id,
}

pub(super) struct Edit {
    origin: Paint,
    visit: Rc<()>,
    draft: EditDraft,
    _path_changes: Option<gpui::Subscription>,
    cancel: FocusHandle,
    apply: FocusHandle,
    restore: FocusHandle,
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
        let caption = self.locale.label(Msg::Source(
            "JSON input · Literal",
            "Đầu vào JSON · Giá trị trực tiếp",
        ));
        let content = if let Some(origin) =
            Paint::project(self, draft).filter(|_| ui::studio_kit_ready(cx))
        {
            let origin = Rc::new(origin);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(self.typed_json_opener(EditKind::Json, &origin, theme, cx))
                        .child(self.typed_json_opener(EditKind::Path, &origin, theme, cx)),
                )
                .children(self.saved_extract_json_destination_button(draft, theme, cx))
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

    fn typed_json_opener(
        &self,
        kind: EditKind,
        origin: &Rc<Paint>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let label = kind.title(self.locale);
        let selector = kind.selector();
        let id = kind.button_id(origin);
        let pressed = Rc::clone(origin);
        let clicked = Rc::clone(origin);
        // GPUI press state follows the painted element identity, not the static
        // debug selector. A different document or node gets a different button.
        button(theme, id)
            .debug_selector(move || selector.into())
            .track_focus(kind.focus(self))
            .aria_label(label)
            .max_w_full()
            .min_w_0()
            .h_auto()
            .min_h(px(metrics::BUTTON))
            .px_2()
            .child(div().min_w_0().whitespace_normal().child(label))
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, w, c| {
                if event.button == MouseButton::Left
                    && !this.can_begin_typed_json(kind, &pressed, w, c)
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
                this.begin_typed_json(kind, &clicked, w, c);
            }))
    }

    fn can_begin_typed_json(&self, kind: EditKind, origin: &Paint, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && self.binding_lens.is_none()
            && self.variables.is_none()
            && self.test_panel.is_none()
            && self.live_presentation.is_none()
            && self.debugger.is_none()
            && self.show_panel(Panel::Properties, w)
            && kind.focus(self).is_rendered(w)
            && ui::studio_kit_ready(c)
            && origin.matches(self)
    }

    fn begin_typed_json(
        &mut self,
        kind: EditKind,
        origin: &Paint,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.can_begin_typed_json(kind, origin, w, c) {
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
        let Some(origin) = Paint::project(self, draft) else {
            return;
        };
        let visit = Rc::new(());
        let buffer = match kind {
            EditKind::Json => {
                // The existing workflow codec stores the value, not source formatting.
                // Its serializer retains numeric spelling through arbitrary_precision.
                let Ok(text) = serde_json::to_string(value.literal.as_value()) else {
                    return;
                };
                match Self::open_json_buffer(text, &visit, w, c) {
                    Ok(buffer) => EditDraft::Json(buffer),
                    Err(_) => {
                        self.set_notice(Msg::CodeLimit, true);
                        c.notify();
                        return;
                    }
                }
            }
            EditKind::Path => {
                let text = value.path.to_owned();
                let theme = self.theme();
                let label = kind.title(self.locale);
                // Required Text uses the native multiline literal primitive, not
                // JSON/Expression validation, mode switching or a path chooser.
                EditDraft::Path(c.new(|cx| TextInput::multiline(theme, &text, label, label, cx)))
            }
        };
        self.cancel_navigation();
        self.cancel_resize();
        c.stop_active_drag(w);
        let cancel = c.focus_handle().tab_stop(true);
        let apply = c.focus_handle().tab_stop(true);
        let path_changes = match &buffer {
            EditDraft::Json(_) => None,
            EditDraft::Path(field) => {
                let painted = Rc::clone(&visit);
                Some(TextInput::observe_committed_changes(
                    field,
                    c,
                    move |this, c| {
                        this.clear_current_typed_json_error(&painted, c);
                    },
                ))
            }
        };
        buffer.focus(w, c);
        self.typed_json_edit = Some(Edit {
            origin,
            visit,
            draft: buffer,
            _path_changes: path_changes,
            cancel,
            apply,
            restore: c.focus_handle(),
            cancel_on_release: false,
            error: None,
        });
        c.notify();
    }

    fn clear_current_typed_json_error(&mut self, visit: &Rc<()>, cx: &mut Context<Self>) {
        let current = !self.file_busy
            && self
                .typed_json_edit
                .as_ref()
                .is_some_and(|edit| Rc::ptr_eq(&edit.visit, visit) && edit.origin.matches(self));
        if current
            && self
                .typed_json_edit
                .as_mut()
                .and_then(|edit| edit.error.take())
                .is_some()
        {
            cx.notify();
        }
    }

    fn open_json_buffer(
        text: String,
        visit: &Rc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> Result<CodeDraft, crate::code_editor::Problem> {
        let host = c.weak_entity();
        let painted = Rc::clone(visit);
        let clear_previous_validation = move |cx: &mut App| {
            if let Some(host) = host.upgrade() {
                host.update(cx, |this, cx| {
                    this.clear_current_typed_json_error(&painted, cx);
                });
            }
        };
        CodeDraft::open_with_code_change(
            &Source::Code(Language::Json, text),
            w,
            c,
            Some(clear_previous_validation),
        )
    }

    fn restore_original_json(&mut self, visit: &Rc<()>, w: &mut Window, c: &mut Context<Self>) {
        let Some(edit) = self.typed_json_edit.as_ref() else {
            return;
        };
        if !Rc::ptr_eq(&edit.visit, visit)
            || !matches!(&edit.draft, EditDraft::Json(_))
            || edit.cancel_on_release
            || edit.draft.composing(c)
            || self.file_busy
            || !w.is_window_active()
            || !edit.restore.is_rendered(w)
            || !edit.origin.matches(self)
        {
            return;
        }
        let Some(origin) = self.document.editable().and_then(|draft| {
            typed_json_binding::selected(draft.selected_node()?, draft.document().variables())
        }) else {
            return;
        };
        let Ok(text) = serde_json::to_string(origin.literal.as_value()) else {
            return;
        };
        let next_visit = Rc::new(());
        let Ok(buffer) = Self::open_json_buffer(text, &next_visit, w, c) else {
            return;
        };
        // Queued actions from the previous staged buffer cannot act on the
        // replacement, even though the authored step and revision are unchanged.
        let edit = self.typed_json_edit.as_mut().expect("current JSON visit");
        edit.visit = next_visit;
        edit.draft = EditDraft::Json(buffer);
        edit.error = None;
        edit.draft.focus(w, c);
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
            let focus = edit.draft.kind().focus(self).clone();
            w.focus(&focus, c);
            c.on_next_frame(w, move |_, w, c| {
                c.on_next_frame(w, move |this, w, c| {
                    if this.typed_json_edit.is_none()
                        && focus.is_focused(w)
                        && !focus.is_rendered(w)
                    {
                        w.focus(this.trigger(crate::workbench::Side::Right, w), c);
                    }
                });
            });
        } else {
            w.focus(self.trigger(crate::workbench::Side::Right, w), c);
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
                let editor = match &edit.draft {
                    EditDraft::Path(field) => {
                        let binding = typed_json_binding::path_change(field.read(c).value());
                        let target = edit.origin.target.clone();
                        self.commit_typed_json_edit(visit, &target, binding, w, c);
                        return;
                    }
                    EditDraft::Json(editor) => editor,
                };
                let text = match editor.apply(c) {
                    Ok(Source::Code(Language::Json, text)) => text,
                    Ok(_) => return,
                    Err(problem) => {
                        let message = problem.message(self.locale);
                        editor.focus_problem(problem, w, c);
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
                            .label(typed_json_binding::literal_message(
                                problem,
                                typed_json_binding::LiteralSurface::Saved,
                            ))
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
                self.commit_typed_json_edit(visit, &target, binding, w, c);
            }
        }
    }

    fn commit_typed_json_edit(
        &mut self,
        visit: &Rc<()>,
        target: &BindingTarget,
        binding: lensweft_editor::Binding,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        match self
            .document
            .editable_mut()
            .expect("checked Draft target")
            .set_saved_extract_json_field(target, binding)
        {
            Ok(changed) => {
                if changed {
                    self.set_notice(Msg::ActionUpdated, false);
                }
                self.close_typed_json(visit, w, c);
            }
            Err(error) => {
                let message = match error {
                    size @ DraftEditError::WireTooLarge => {
                        crate::model::bounded_authoring_error(size)
                    }
                    DraftEditError::Edit(_) => Msg::Source(
                        "This value could not be saved in the workflow. Check its size or cancel.",
                        "Không lưu được giá trị này vào quy trình. Kiểm tra kích thước hoặc hủy.",
                    ),
                };
                let message = self.locale.label(message).to_owned();
                let edit = self.typed_json_edit.as_mut().expect("current typed edit");
                edit.error = Some(message);
                edit.draft.focus(w, c);
                c.notify();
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
        let title = edit.draft.kind().title(locale);
        let cancel = locale.label(Msg::Cancel);
        let apply = locale.label(Msg::Apply);
        let visit = edit.visit.clone();
        let keyboard = visit.clone();
        let release = visit.clone();
        let cancel_visit = visit.clone();
        let apply_visit = visit.clone();
        let restore_visit = visit.clone();
        let restore = locale.label(Msg::Source(
            "Restore original JSON",
            "Khôi phục JSON ban đầu",
        ));
        let host = c.weak_entity();
        let editor_height =
            (f32::from(window_frame::screen_size(w).height) - 150.).clamp(86., 450.);
        let body = match &edit.draft {
            EditDraft::Json(draft) => draft
                .view(locale, editor_height, move |request, w, c| {
                    if let Some(host) = host.upgrade() {
                        host.update(c, |s, c| s.typed_json_request(&visit, *request, w, c));
                    }
                })
                .into_any_element(),
            EditDraft::Path(field) => div()
                .id("typed-json-path-scroll")
                .max_h(px(editor_height))
                .overflow_y_scroll()
                .child(field.clone())
                .into_any_element(),
        };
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
                        if key.key == "r" && key.modifiers == Modifiers::alt()
                            && edit.draft.focus_handle(c).is_focused(w)
                            && matches!(&edit.draft, EditDraft::Json(_))
                        {
                            if !event.is_held {
                                this.restore_original_json(&keyboard, w, c);
                            }
                        } else if key.key == "tab" && matches!(key.modifiers, m if m == Modifiers::default() || m == Modifiers::shift()) {
                            let handles = [edit.draft.focus_handle(c), edit.cancel.clone(), edit.apply.clone()];
                            let Some(index) = handles.iter().position(|handle| handle.is_focused(w)) else { return };
                            let next = if key.modifiers.shift { (index + 2) % handles.len() } else { (index + 1) % handles.len() };
                            w.focus(&handles[next], c);
                        } else if key.key == "escape" && key.modifiers == Modifiers::default()
                            && (edit.cancel.is_focused(w) || edit.apply.is_focused(w)
                                || (matches!(&edit.draft, EditDraft::Path(_))
                                    && edit.draft.focus_handle(c).is_focused(w)))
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
                    .child(crate::ui::dialog::footer()
                        .when(matches!(&edit.draft, EditDraft::Json(_)), |footer| {
                            footer.child(button(theme, &edit.restore)
                                .debug_selector(|| "typed-json-restore-original".into())
                                .track_focus(&edit.restore).tab_stop(false)
                                .aria_label(restore).aria_keyshortcuts("Alt+R").px_2().child(restore)
                                .on_click(c.listener(move |this, _, w, c| {
                                    this.restore_original_json(&restore_visit, w, c);
                                })))
                        })
                        .child(crate::ui::dialog::secondary(theme, button(theme, &edit.cancel)).track_focus(&edit.cancel).aria_label(cancel).px_2().child(cancel)
                            .debug_selector(|| "typed-json-cancel".into())
                            .on_click(c.listener(move |this, _, w, c| {
                                if this.typed_json_edit.as_ref().is_some_and(|edit| !edit.draft.composing(c)) {
                                    this.close_typed_json(&cancel_visit, w, c);
                                }
                            })))
                        .child(crate::ui::dialog::primary(theme, button_base(theme, &edit.apply)).track_focus(&edit.apply).aria_label(apply).px_2().child(apply)
                            .debug_selector(|| "typed-json-apply".into())
                            .on_click(c.listener(move |this, _, w, c| this.typed_json_request(&apply_visit, Request::Apply, w, c))))),
            )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "typed_json_editor_test.rs"]
mod tests;
