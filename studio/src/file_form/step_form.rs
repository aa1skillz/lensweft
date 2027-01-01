//! The form of a saved step: the rows that a new step has, with the settings of
//! this one. What it says to apply goes through the same checks as Add, and
//! changes the step at its place.
use super::*;

impl BindingForm {
    /// The form is about a step that is in the workflow already.
    pub(in crate::studio) fn of_step(&self) -> bool {
        self.editing() || self.changes.is_some()
    }
}

impl BindingForm {
    /// The value that the saved step reads in this row.
    pub(super) fn saved_input<'a>(&self, draft: &'a Draft, row: &Row) -> Option<&'a Id> {
        let Node::Action {
            action: Action::Catalog(step),
            ..
        } = self.live_saved_step(draft)?
        else {
            return None;
        };
        match step.bindings().inputs.get(row.field.key)? {
            Input::Variable(id) => Some(id),
            _ => None,
        }
    }
}

impl BindingForm {
    /// A field that nobody left is not wrong yet.
    pub(in crate::studio) fn forget_refusal(&self) {
        if let Some(refusal) = &self.inline_refusal {
            refusal.reset();
        }
    }

    fn row_of(&self, at: usize) -> Option<usize> {
        let field = self.entry.fields().nth(at)?;
        { self.rows.iter() }
            .position(|row| row.field.key == field.key && row.field.role == field.role)
    }

    pub(in crate::studio) fn row_with_keys(&self, window: &Window, cx: &App) -> Option<usize> {
        (0..self.rows.len()).find(|&row| {
            let controls = self.row_controls(row, &self.rows[row], cx);
            controls.iter().any(|stop| stop.is_focused(window))
        })
    }

    /// The values that the result can have, besides a new one.
    #[cfg(test)]
    pub(in crate::studio) fn values_there(&self) -> Vec<Id> {
        let result = self.rows.last().into_iter().flat_map(|row| &row.choices);
        result.map(|(id, _)| id.clone()).collect()
    }

    #[cfg(test)]
    pub(in crate::studio) fn at_field(&self, at: usize, window: &Window, cx: &App) -> bool {
        let row = self.row_of(at);
        row.is_some() && row == self.row_with_keys(window, cx)
    }

    /// Go to a field, named by its place among the fields of the action. False
    /// when the form has nothing there that takes the keyboard.
    pub(in crate::studio) fn focus_field(
        &self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> bool {
        let Some(row) = self.row_of(at) else {
            return false;
        };
        let controls = self.row_controls(row, &self.rows[row], cx);
        let Some(first) = controls.first() else {
            return false;
        };
        window.focus(first, cx);
        self.reveal_focus(window, cx);
        true
    }
}

impl Studio {
    /// Open the form of the chosen action step, if its settings fit in the rows.
    /// A step where they do not is only shown.
    pub(in crate::studio) fn open_action_step(
        &mut self,
        card: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        if self.picker.is_some() || !draft.additional_steps.is_empty() {
            return;
        }
        let Some((entry, target)) = self.selected_entry(draft).zip(draft.target_of_selection())
        else {
            return;
        };
        self.open_picker(target, Some(card), true, window, cx);
        self.configure_rows(entry, FormMode::Insert, true, window, cx);
        if self.picker.as_ref().is_some_and(Picker::searching) {
            self.close_picker(window, cx);
        }
    }

    /// The values of an action step that has no form here.
    pub(in crate::studio) fn shown_action_step(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let entry = self
            .selected_entry(draft)
            .filter(|entry| entry.id != crate::catalog::LOG.id)?;
        let Some(Node::Action {
            action: Action::Catalog(step),
            ..
        }) = draft.selected_node()
        else {
            return None;
        };
        let locale = self.locale;
        let variables = draft.document().variables();
        let names = name_counts(variables);
        let fields = entry.fields().map(|field| {
            let (value, _) =
                saved_all::summary(entry, field, step.bindings(), variables, &names, locale);
            field_anatomy::row()
                .child(
                    div()
                        .text_color(rgb(theme.muted))
                        .child(form_label(entry, field, locale)),
                )
                .child(field_anatomy::held(value, None, theme))
        });
        let words = Msg::Source(
            "This step cannot be changed here yet.",
            "Chưa thể sửa bước này ở đây.",
        );
        Some(
            div()
                .debug_selector(|| "step-only-shown".into())
                .flex()
                .flex_col()
                .gap_3()
                .px_4()
                .pb_3()
                .children(self.step_notes(draft, theme, cx))
                .children(fields)
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(locale.label(words)),
                ),
        )
    }
}
