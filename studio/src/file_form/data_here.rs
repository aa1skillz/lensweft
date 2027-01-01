//! In a text field, "{" as its first character and Alt+B choose data in place
//! of typed text. The choice above the field does the same for the pointer.
use super::*;

impl BindingForm {
    /// Every field gets its name and its example from the table of words.
    pub(super) fn say_what_to_type(&self, locale: Locale, cx: &mut Context<Studio>) {
        for row in &self.rows {
            let Some(editor) = &row.input else { continue };
            let label = form_label(self.entry, row.field, locale);
            let example = crate::catalog::words::example(self.entry.id, row.field);
            let example = example.map_or("", |example| locale.label(example));
            editor
                .entity()
                .update(cx, |input, _| input.say(label, example));
        }
    }

    /// Listen to the text fields that data can fill.
    pub(super) fn watch_for_data(&mut self, window: &mut Window, cx: &mut Context<Studio>) {
        let fields = { self.rows.iter().enumerate() }
            .filter(|(_, row)| !row.choices.is_empty() || row.text_modes.is_some())
            .filter_map(|(at, row)| Some((at, row.shown_input()?.clone())));
        self.typed_data = fields
            .map(|(at, input)| {
                let mut before = input.read(cx).value().to_owned();
                cx.observe_in(&input, window, move |studio, input, window, cx| {
                    let input = input.read(cx);
                    if input.is_composing() || input.value() == before {
                        return;
                    }
                    let asks = before.is_empty() && input.value() == "{";
                    input.value().clone_into(&mut before);
                    if one_field::lists()
                        && let Some(Phase::Bindings(form)) =
                            studio.picker.as_mut().map(|picker| &mut picker.phase)
                        && let Some(row) = form.rows.get_mut(at)
                    {
                        row.follow_typing(before.is_empty());
                    }
                    if asks {
                        studio.use_data(at, window, cx);
                    }
                })
            })
            .collect();
        let names = self.rows.iter().filter_map(|row| row.new_local.as_ref());
        // Another name takes the reason away, as in every other field.
        self.typed_data.extend(names.map(|own| {
            let mut before = own.name.read(cx).value().to_owned();
            cx.observe(&own.name, move |studio, name, cx| {
                let name = name.read(cx).value();
                if name != before {
                    name.clone_into(&mut before);
                    if let Some(picker) = &mut studio.picker {
                        picker.error = None;
                    }
                }
            })
        }));
    }
}

impl Studio {
    /// Alt+B in the text of a field.
    pub(super) fn data_by_key(
        &mut self,
        at: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let alt = event.keystroke.modifiers == gpui::Modifiers::alt();
        if !alt || event.keystroke.key != "b" {
            return;
        }
        let Some(Phase::Bindings(form)) = self.picker.as_ref().map(|picker| &picker.phase) else {
            return;
        };
        let typed = |row: &Row| {
            let input = row.literal().filter(|_| !row.choices.is_empty());
            input.is_some_and(|input| input.focus_handle(cx).is_focused(window))
        };
        if form.rows.get(at).is_some_and(typed) {
            window.prevent_default();
            cx.stop_propagation();
            if !event.is_held {
                self.use_data(at, window, cx);
            }
        }
    }

    fn use_data(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Picker {
            phase: Phase::Bindings(form),
            error,
            ..
        }) = &mut self.picker
        else {
            return;
        };
        if form.composing(cx) || form.inline.is_some() {
            return;
        }
        let Some(row) = form.rows.get_mut(at).filter(|row| !row.choices.is_empty()) else {
            return;
        };
        let Some(input) = row.literal().cloned() else {
            return;
        };
        if one_field::lists() {
            if input.read(cx).value() == "{" {
                input.update(cx, |input, cx| input.restore_value("", window, cx));
            }
            self.open_field_list(at, true, window, cx);
            return;
        }
        let choice = row.focus.clone();
        if row.text_modes.is_none() {
            row.index = row.options.len() + 1;
            *error = None;
            window.focus(&choice, cx);
        } else {
            window.focus(&choice, cx);
            let data = BindingChoiceIntent::TextMode(TextMode::Variable);
            self.stage_binding_choice(at, &choice, data, window, cx);
        }
        let Some(Phase::Bindings(form)) = self.picker.as_ref().map(|picker| &picker.phase) else {
            return;
        };
        let row = &form.rows[at];
        if row.literal().is_some() {
            // No step before this one makes such a value: the text stays text.
            window.focus(&input.focus_handle(cx), cx);
            return;
        }
        window.focus(row.variable_focus().unwrap_or(&row.focus), cx);
        form.reveal_focus(window, cx);
        if input.read(cx).value() == "{" {
            input.update(cx, |input, cx| input.restore_value("", window, cx));
        }
        cx.notify();
    }
}
