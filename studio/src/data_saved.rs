//! Saved defaults for Run inputs, edited in Data.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use gpui::EntityInputHandler as _;
use lensweft_editor::workflow::DraftEditError;
use lensweft_editor::{Command as Edit, EditError, SavedValue};
use view::say;

pub(super) struct SavedField {
    pin: DraftPin,
    id: Id,
    ty: Scalar,
    /// What the file has now.
    was: Option<SavedValue>,
    masked: bool,
    locale: Locale,
    input: Entity<TextInput>,
    /// What was wrong with exactly this text.
    refused: Option<(String, Msg)>,
    choice: [FocusHandle; 2],
    ask: FocusHandle,
    _watch: [Subscription; 2],
}

impl SavedField {
    pub(super) fn is_of(&self, variable: &Id) -> bool {
        self.id == *variable
    }

    pub(super) fn pending(&self, cx: &App) -> bool {
        if self.masked {
            return false;
        }
        let raw = self.input.read(cx).value();
        match self.was.as_ref() {
            Some(SavedValue::Text(text)) => raw != text.as_str(),
            Some(SavedValue::Boolean(_)) => false,
            Some(value) => raw != typed(value),
            None => !raw.is_empty(),
        }
    }

    fn refusal(&self, cx: &App) -> Option<Msg> {
        let (text, words) = self.refused.as_ref()?;
        (text == self.input.read(cx).value()).then_some(*words)
    }

    pub(super) fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(super) fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_owned()
    }

    /// What brings the keyboard to it.
    pub(super) fn first(&self, cx: &App) -> FocusHandle {
        if self.masked {
            return self.ask.clone();
        }
        match self.ty {
            Scalar::Boolean => self.choice[0].clone(),
            _ => self.input.focus_handle(cx),
        }
    }
}

/// The value as it is typed.
pub(in crate::studio) fn typed(value: &SavedValue) -> String {
    match value {
        SavedValue::Text(text) => text.clone(),
        SavedValue::Integer(amount) => amount.to_string(),
        SavedValue::Boolean(yes) => yes.to_string(),
        SavedValue::Date(day) => day.to_string(),
    }
}

/// The value as a run takes it.
pub(in crate::studio) fn for_a_run(value: &SavedValue) -> Value {
    match value {
        SavedValue::Text(text) => Value::Text(text.as_str().into()),
        SavedValue::Integer(amount) => Value::Integer(*amount),
        SavedValue::Boolean(yes) => Value::Boolean(*yes),
        SavedValue::Date(day) => Value::Date(*day),
    }
}

/// The value on one short line.
pub(in crate::studio) fn shown(value: &SavedValue, locale: Locale) -> String {
    const LONGEST: usize = 60;
    match value {
        SavedValue::Boolean(true) => say(locale, "Yes", "Có").into(),
        SavedValue::Boolean(false) => say(locale, "No", "Không").into(),
        SavedValue::Text(text)
            if text.chars().take(LONGEST).all(char::is_whitespace) && text.len() <= LONGEST =>
        {
            say(locale, "Empty", "Trống").into()
        }
        value => {
            let text = if let SavedValue::Text(text) = value {
                safe_excerpt(text, locale)
            } else {
                typed(value)
            };
            let mut line: String = text
                .chars()
                .map(|one| if one.is_control() { ' ' } else { one })
                .take(LONGEST)
                .collect();
            if line.len() < text.len() {
                line.push('…');
            }
            line
        }
    }
}

fn parsed(ty: Scalar, raw: &str) -> Result<Option<SavedValue>, Msg> {
    if raw.is_empty() {
        return Ok(None);
    }
    parse_default(ty, raw).map(Some)
}

pub(super) fn parse_default(ty: Scalar, raw: &str) -> Result<SavedValue, Msg> {
    // White space is part of a text and of nothing else.
    let raw = if ty == Scalar::Text { raw } else { raw.trim() };
    Ok(match in_memory_run::answered(ty, raw)? {
        Value::Text(_) => SavedValue::Text(raw.into()),
        Value::Integer(amount) => SavedValue::Integer(amount),
        Value::Boolean(yes) => SavedValue::Boolean(yes),
        Value::Date(day) => SavedValue::Date(day),
        _ => return Err(Msg::BindingUnavailable),
    })
}

impl Studio {
    /// The field of the chosen one. The same one stays while its value does, so
    /// what is being typed is never lost to a change somewhere else.
    pub(super) fn open_saved_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(pin), Some(draft), Some(page)) = (
            DraftPin::current(self),
            self.document.editable(),
            self.data.0.as_mut(),
        ) else {
            return;
        };
        let document = draft.document();
        let variable = page.chosen.as_ref().and_then(|id| {
            let mut all = document.variables().iter();
            all.find(|one| {
                one.id == *id
                    && (!sensitive(&one.name) || document.saved_value(id).is_some())
                    && one.scope == Scope::Input
                    && SavedValue::TYPES.contains(&one.ty)
            })
        });
        let Some(variable) = variable else {
            if let Some(page) = &mut self.data.0 {
                page.saved = None;
            }
            return;
        };
        let was = document.saved_value(&variable.id).cloned();
        let masked = sensitive(&variable.name)
            || matches!(&was, Some(SavedValue::Text(text)) if private_values::needs_mask(text));
        let mut old = page.saved.as_mut().filter(|old| old.is_of(&variable.id));
        if let Some(old) = old
            .as_mut()
            .filter(|old| old.masked == masked && old.was == was && old.locale == self.locale)
        {
            if !old.pending(cx) {
                old.pin = pin;
            }
            return;
        }
        let keys = old.is_some_and(|old| old.first(cx).is_focused(window));
        let (theme, locale) = (self.theme(), self.locale);
        let hint = match variable.ty {
            Scalar::Integer => say(locale, "A whole number, like 25", "Số nguyên, ví dụ 25"),
            Scalar::Date => say(
                locale,
                "A day, like 2026-12-31",
                "Một ngày, ví dụ 2026-12-31",
            ),
            _ => say(locale, "A text", "Một đoạn chữ"),
        };
        let name = format!(
            "{} · {}",
            variable.name,
            say(locale, "Saved value", "Giá trị lưu sẵn")
        );
        let text = was
            .as_ref()
            .filter(|_| !masked)
            .map(typed)
            .unwrap_or_default();
        let input = cx.new(|cx| {
            match variable.ty {
                Scalar::Text => TextInput::new(theme, "", hint, cx),
                _ => TextInput::single_line(theme, "", hint, cx),
            }
            .with_accessible_name(name)
            .with_offered_value(&text)
        });
        let focus = input.focus_handle(cx);
        let left = cx.on_focus_out(&focus, window, |s, _, w, c| {
            s.keep_saved_value(w, c);
        });
        let changed = cx.observe(&input, |_, _, cx| cx.notify());
        let stop = || cx.focus_handle().tab_stop(true);
        let field = SavedField {
            pin,
            id: variable.id.clone(),
            ty: variable.ty,
            was,
            masked,
            locale,
            input,
            refused: None,
            choice: [stop(), stop()],
            ask: stop(),
            _watch: [left, changed],
        };
        if keys {
            window.focus(&field.first(cx), cx);
        }
        if let Some(page) = &mut self.data.0 {
            page.saved = Some(field);
        }
    }

    /// A new one that is given and not made gets its value next, if it has one.
    pub(super) fn focus_saved_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.data.0.as_ref().and_then(|page| page.saved.as_ref());
        if let Some(first) = first.map(|field| field.first(cx)) {
            self.show_detail(true, window, cx);
            window.focus(&first, cx);
        }
    }

    /// What was typed goes into the workflow. False: it cannot, and the field
    /// says why.
    pub(in crate::studio) fn keep_saved_value(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.data.0.as_ref().and_then(|page| page.saved.as_ref());
        let Some((input, ty, was)) = field
            .filter(|field| !field.masked)
            .map(|field| (field.input.clone(), field.ty, field.was.clone()))
        else {
            return true;
        };
        if self.blocked(cx) || ty == Scalar::Boolean {
            return true;
        }
        if input.read(cx).is_composing() {
            input.update(cx, |input, cx| input.unmark_text(window, cx));
        }
        let raw = input.read(cx).value().to_owned();
        if raw == was.as_ref().map(typed).unwrap_or_default() {
            return true;
        }
        match parsed(ty, &raw) {
            Ok(value) => self.save_value(value, window, cx),
            Err(words) => self.refuse_saved_value(words, cx),
        }
    }

    /// Keeps it before something else is done. True: it cannot be, so the field
    /// comes into sight and what was asked for has to wait.
    pub(in crate::studio) fn saved_value_holds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.keep_saved_value(window, cx) {
            return false;
        }
        self.focus_saved_field(window, cx);
        true
    }

    /// Undo while something is being written takes back that, not the workflow.
    pub(in crate::studio) fn undo_in_saved_value(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.data.0.as_mut().and_then(|page| page.saved.as_mut());
        let Some(field) = field.filter(|one| one.input.focus_handle(cx).is_focused(window)) else {
            return false;
        };
        let text = field.was.as_ref().map(typed).unwrap_or_default();
        if field.input.read(cx).value() == text {
            return false;
        }
        field.refused = None;
        let input = field.input.clone();
        input.update(cx, |input, cx| input.restore_value(&text, window, cx));
        self.open_saved_field(window, cx);
        cx.notify();
        true
    }

    fn refuse_saved_value(&mut self, words: Msg, cx: &mut Context<Self>) -> bool {
        let field = self.data.0.as_mut().and_then(|page| page.saved.as_mut());
        if let Some(field) = field {
            field.refused = Some((field.input.read(cx).value().to_owned(), words));
            cx.notify();
        }
        false
    }

    fn save_value(
        &mut self,
        value: Option<SavedValue>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.blocked(cx) {
            return true;
        }
        let Some(field) = self.data.0.as_ref().and_then(|page| page.saved.as_ref()) else {
            return true;
        };
        if !field.pin.same_steps(self) {
            return self.refuse_saved_value(
                Msg::Source(
                    "The workflow changed. Press Esc and edit the value again.",
                    "Quy trình đã thay đổi. Nhấn Esc rồi sửa lại giá trị.",
                ),
                cx,
            );
        }
        let variable = field.id.clone();
        let Some(draft) = self.document.editable_mut() else {
            return true;
        };
        let document = draft.document();
        let (workflow, revision) = (document.id().clone(), document.revision());
        let done = draft
            .workflow_draft_mut()
            .dispatch_with_diagnostic(Edit::SetSavedValue {
                workflow,
                revision,
                variable,
                value: value.clone(),
            });
        let changed = draft.document().revision() != revision;
        match done {
            Ok(()) => {}
            Err(DraftEditError::WireTooLarge) => {
                return self.refuse_saved_value(variables::TOO_LARGE, cx);
            }
            Err(DraftEditError::Edit(EditError::TextLimit { .. })) => {
                return self.refuse_saved_value(in_memory_run::TEXT_TOO_LONG, cx);
            }
            Err(DraftEditError::Edit(_)) => {
                return self.refuse_saved_value(Msg::VariableFailed, cx);
            }
        }
        // The same field goes on, with the value in its one form.
        let text = value.as_ref().map(typed).unwrap_or_default();
        let field = self.data.0.as_mut().and_then(|page| page.saved.as_mut());
        if let Some(field) = field {
            (field.was, field.refused) = (value.clone(), None);
            let input = field.input.clone();
            input.update(cx, |input, cx| input.restore_value(&text, window, cx));
        }
        if changed {
            let words = match value {
                Some(_) => Msg::Source(
                    "Saved in the workflow · Ctrl+Z to undo",
                    "Đã lưu vào quy trình · Ctrl+Z để hoàn tác",
                ),
                None => Msg::Source(
                    "Saved value cleared · Ctrl+Z to undo",
                    "Đã xóa giá trị lưu sẵn · Ctrl+Z để hoàn tác",
                ),
            };
            self.set_notice(words, false);
            self.fill_data(window, cx);
        }
        cx.notify();
        true
    }

    /// Escape: the field has again what the file has.
    fn leave_saved_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.data.0.as_mut().and_then(|page| page.saved.as_mut());
        let Some(field) = field else { return };
        field.refused = None;
        let text = field.was.as_ref().map(typed).unwrap_or_default();
        let (input, id) = (field.input.clone(), field.id.clone());
        input.update(cx, |input, cx| input.restore_value(&text, window, cx));
        self.open_saved_field(window, cx);
        self.focus_data_item(&id, window, cx);
        cx.notify();
    }

    pub(super) fn saved_value_view(
        &self,
        page: &Page,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let field = { page.saved.as_ref() }.filter(|field| field.is_of(&variable.id))?;
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let title = say(locale, "Saved value", "Giá trị lưu sẵn");
        let ask = field.was.is_some().then(|| {
            let words = say(locale, "Clear saved value", "Xóa giá trị lưu sẵn");
            let ask = parts
                .button("data-saved-ask", Button::Quiet, words, None)
                .debug_selector(|| "data-saved-ask".into())
                .flex_none()
                .track_focus(&field.ask);
            in_memory_run::pressed(ask, cx, |s, w, c| {
                let id = s
                    .data
                    .0
                    .as_ref()
                    .and_then(|p| p.saved.as_ref())
                    .map(|f| f.id.clone());
                if s.save_value(None, w, c)
                    && let Some(id) = id
                {
                    s.focus_data_item(&id, w, c);
                }
            })
        });
        if field.masked {
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .child(parts.caption(if sensitive(&variable.name) {
                        hidden(locale)
                    } else {
                        field
                            .was
                            .as_ref()
                            .map(|v| shown(v, locale))
                            .unwrap_or_default()
                    }))
                    .children(ask),
            );
        }
        let editor = match field.ty {
            Scalar::Boolean => {
                let choices = [
                    (true, say(locale, "Yes", "Có"), "data-saved-yes"),
                    (false, say(locale, "No", "Không"), "data-saved-no"),
                ];
                let choices = choices.into_iter().zip(&field.choice);
                let choices = choices.map(|((yes, words, id), focus)| {
                    let on = field.was == Some(SavedValue::Boolean(yes));
                    let choice = parts
                        .segment(id, words, on)
                        .debug_selector(move || id.into())
                        .flex_none()
                        .track_focus(focus);
                    in_memory_run::pressed(choice, cx, move |s, w, c| {
                        s.save_value(Some(SavedValue::Boolean(yes)), w, c);
                    })
                });
                parts
                    .segments("data-saved-choice", format!("{} · {title}", variable.name))
                    .flex_none()
                    .children(choices)
                    .into_any_element()
            }
            _ => div()
                .debug_selector(|| "data-saved".into())
                .key_context("StepName")
                .on_action(cx.listener(|s, _: &Submit, w, c| {
                    if s.keep_saved_value(w, c)
                        && let Some(id) = s.data.0.as_ref().and_then(|page| page.chosen.clone())
                    {
                        s.focus_data_item(&id, w, c);
                    }
                }))
                .on_action(cx.listener(|s, _: &Dismiss, w, c| s.leave_saved_value(w, c)))
                .flex_1()
                .min_w(px(160.))
                .max_w(px(420.))
                .child(field.input.clone())
                .into_any_element(),
        };
        let wrong = field.refusal(cx).map(|words| locale.label(words));
        let note = match field.was {
            _ if field.pending(cx) => say(
                locale,
                "Unsaved changes. Press Enter or leave the field to apply. Esc discards changes. Never enter a password.",
                "Chưa lưu thay đổi. Nhấn Enter hoặc rời ô để áp dụng. Nhấn Esc để bỏ thay đổi. Đừng nhập mật khẩu.",
            ),
            Some(_) => say(
                locale,
                "Runs use this value when a step needs the input. It is saved in the workflow file, so never put a password here.",
                "Lượt chạy dùng giá trị này khi có bước cần đầu vào. Giá trị nằm trong tệp quy trình, nên đừng để mật khẩu ở đây.",
            ),
            None => say(
                locale,
                "With no saved value, runs can ask for it when a step uses this input.",
                "Khi chưa có giá trị lưu sẵn, lượt chạy có thể hỏi nếu có bước dùng đầu vào này.",
            ),
        };
        Some(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .px_4()
                .py_2()
                .child(view::heading(title, theme))
                .child(
                    div()
                        .flex()
                        // In a narrow panel the button goes below the field.
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(editor)
                        .children(ask),
                )
                .children(wrong.map(|words| {
                    div()
                        .id("data-saved-wrong")
                        .debug_selector(|| "data-saved-wrong".into())
                        .role(Role::Alert)
                        .aria_label(words)
                        .whitespace_normal()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.danger))
                        .child(words)
                }))
                .child(
                    parts
                        .note(note)
                        .id("data-saved-note")
                        .role(Role::Label)
                        .aria_label(note),
                ),
        )
    }
}
