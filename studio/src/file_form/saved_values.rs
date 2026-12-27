//! What each field of an Edit All form held when it opened. The form marks a
//! field that differs and offers to put that one field back. Staged state only:
//! nothing here writes a binding, an Undo entry or another field.
use super::*;

/// Every control of a row, so a reset also restores the inactive ones.
pub(super) struct Held {
    literal: Option<String>,
    browser_target: Option<[String; 7]>,
    index: usize,
    mode: Option<(TextMode, Option<Id>)>,
}

impl Held {
    pub(super) fn of(row: &Row, cx: &App) -> Self {
        Self {
            literal: row
                .input
                .as_ref()
                .map(|input| input.entity().read(cx).value().to_owned()),
            browser_target: row.browser_target.as_ref().map(|target| {
                target
                    .all_inputs()
                    .map(|input| input.read(cx).value().to_owned())
            }),
            index: row.index,
            mode: row
                .text_modes
                .as_ref()
                .map(|mode| (mode.mode, mode.variable_id.clone())),
        }
    }

    /// In text modes, only the control in use counts. Target is a group whose
    /// reset also covers values typed under a different locator kind.
    pub(super) fn differs(&self, row: &Row, cx: &App) -> bool {
        if let (Some(held), Some(target)) = (&self.browser_target, &row.browser_target) {
            return target
                .all_inputs()
                .into_iter()
                .zip(held)
                .any(|(input, text)| input.read(cx).value() != text);
        }
        match (&self.mode, &row.text_modes) {
            (Some((mode, variable)), Some(now)) => {
                if *mode != now.mode {
                    return true;
                }
                match mode {
                    TextMode::Unset => false,
                    TextMode::Variable => *variable != now.variable_id,
                    TextMode::Value => self.literal_differs(row, cx),
                }
            }
            _ => self.index != row.index || self.literal_differs(row, cx),
        }
    }

    fn literal_differs(&self, row: &Row, cx: &App) -> bool {
        match (&self.literal, row.literal()) {
            (Some(held), Some(input)) => input.read(cx).value() != held,
            _ => false,
        }
    }
}

pub(super) struct SavedValues(Vec<(Held, FocusHandle)>);

impl SavedValues {
    /// Display units rewrite the text of an unchanged Duration, so a form that
    /// offers them has no comparison that is always true.
    pub(super) fn new(mode: FormMode, rows: &[Row], units: bool, cx: &mut App) -> Option<Self> {
        (matches!(mode, FormMode::All) && !units).then(|| {
            Self(
                rows.iter()
                    .map(|row| (Held::of(row, cx), cx.focus_handle()))
                    .collect(),
            )
        })
    }
}

impl BindingForm {
    /// The reset control of a row, present only while the row differs. It stays
    /// out of the Tab ring, so typing and Tab still walk from field to field.
    pub(super) fn reset_focus(&self, index: usize, cx: &App) -> Option<&FocusHandle> {
        let (held, reset) = self.saved_values.as_ref()?.0.get(index)?;
        held.differs(self.rows.get(index)?, cx).then_some(reset)
    }
}

impl Studio {
    /// Alt+Backspace anywhere in a changed field resets it.
    pub(super) fn reset_by_key<E: InteractiveElement>(
        &self,
        form: &BindingForm,
        index: usize,
        line: E,
        cx: &Context<Self>,
    ) -> E {
        let Some(painted) = form.reset_focus(index, cx).cloned() else {
            return line;
        };
        line.on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
            if event.keystroke.key != "backspace"
                || event.keystroke.modifiers != gpui::Modifiers::alt()
            {
                return;
            }
            w.prevent_default();
            c.stop_propagation();
            if !event.is_held {
                s.reset_field(index, &painted, w, c);
            }
        }))
    }

    /// The field heading, with the changed state in words beside its reset.
    pub(super) fn changed_heading(
        &self,
        form: &BindingForm,
        index: usize,
        heading: Stateful<Div>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        if form.saved_values.is_none() {
            return heading.into_any_element();
        }
        let locale = self.locale;
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            // Reserved, so the fields below never move when a value changes.
            .min_h(px(24.))
            .child(heading.flex_1());
        let Some(reset) = form.reset_focus(index, cx).cloned() else {
            return row.into_any_element();
        };
        let name = form_label(form.entry, form.rows[index].field, locale);
        let label = format!(
            "{}: {name}",
            locale.label(Msg::Source("Reset field", "Đặt lại trường"))
        );
        let description = locale.label(Msg::Source(
            "Puts back what this field held when the form opened. Other fields keep their changes.",
            "Trả trường này về như khi mở biểu mẫu. Các trường khác giữ nguyên thay đổi.",
        ));
        let (painted, by_key) = (reset.clone(), reset.clone());
        row.child(
            div()
                .debug_selector(move || format!("field-changed-{index}"))
                .flex_none()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.accent))
                .child(locale.label(Msg::Source("Changed", "Đã đổi"))),
        )
        .child(
            button(theme, ("field-reset", index))
                .debug_selector(move || format!("field-reset-{index}"))
                .track_focus(&reset)
                .size(px(24.))
                .justify_center()
                .aria_label(label.clone())
                .aria_description(description)
                .aria_keyshortcuts("Alt+Backspace")
                .tooltip(super::super::commands::tip(
                    theme,
                    &format!("{label} (Alt+Backspace). {description}"),
                ))
                .child(Icon::Undo.glyph(theme.muted))
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                    c.stop_propagation();
                    s.reset_field(index, &by_key, w, c);
                }))
                .on_click(cx.listener(move |s, _, w, c| s.reset_field(index, &painted, w, c))),
        )
        .into_any_element()
    }

    fn reset_field(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
        else {
            return;
        };
        let current = self.document.editable().is_some_and(|draft| {
            form.edit.is_some()
                && draft.binding_target() == form.edit
                && form
                    .saved_field_pin
                    .as_ref()
                    .is_none_or(|pin| pin.matches_draft(&self.document_session, draft))
        });
        if !current
            || self.file_busy
            || !painted.is_rendered(window)
            || form.composing(cx)
            || form.reset_focus(index, cx) != Some(painted)
        {
            return;
        }
        let Some(picker) = &mut self.picker else {
            return;
        };
        let Phase::Bindings(form) = &mut picker.phase else {
            return;
        };
        let (Some(saved), Some(row)) = (&form.saved_values, form.rows.get_mut(index)) else {
            return;
        };
        let held = &saved.0[index].0;
        row.index = held.index;
        if let (Some(mode), Some((kind, variable))) = (&mut row.text_modes, &held.mode) {
            mode.mode = *kind;
            mode.variable_id.clone_from(variable);
        }
        if let (Some(input), Some(text)) = (&row.input, &held.literal) {
            input
                .entity()
                .update(cx, |input, cx| input.restore_value(text, window, cx));
        }
        if let (Some(target), Some(values)) = (&row.browser_target, &held.browser_target) {
            for (input, text) in target.all_inputs().into_iter().zip(values) {
                input.update(cx, |input, cx| input.restore_value(text, window, cx));
            }
        }
        // A refusal shown beside another field stays until that field is repaired.
        if !form
            .inline_refusal
            .as_ref()
            .is_some_and(|inline| inline.is_shown())
        {
            picker.error = None;
        }
        form.focus_refused_row(index, window, cx);
        cx.notify();
    }
}
