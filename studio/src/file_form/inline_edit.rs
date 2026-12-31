//! Edit one saved field right where Properties shows it. This is a second host
//! for the existing forms, not a second form: the staged rows, every validator
//! and the one typed command stay those of the dialog. What a field row cannot
//! hold (a variable, a path chooser, a refusal in another field) moves to the
//! dialog with the same staged text.
use super::*;
use gpui::EntityInputHandler;

/// One field of an open form, shown in its Properties row.
pub(super) struct Visit {
    row: usize,
    /// The row's own handle, so closing gives focus back to the same field.
    scope: FocusHandle,
    held: saved_values::Held,
    /// Opened from Not set, which an empty field keeps.
    unset: bool,
    /// One per choice, in `choices` order. Arrow keys move inside the group.
    options: Vec<FocusHandle>,
    variable: FocusHandle,
    _watch: Vec<gpui::Subscription>,
}

impl Visit {
    fn focus(&self, row: &Row, cx: &App) -> FocusHandle {
        if let Some(input) = row.literal() {
            return input.focus_handle(cx);
        }
        choices(row, Locale::En)
            .iter()
            .position(|(index, _)| *index == row.index)
            .and_then(|at| self.options.get(at))
            .or(self.options.first())
            .unwrap_or(&self.scope)
            .clone()
    }
}

/// The closed set of values of a row, with the row index each one stages.
fn choices(row: &Row, locale: Locale) -> Vec<(usize, &'static str)> {
    if let Some(option) = CsvReadOption::exact(row.field).filter(|_| !row.options.is_empty()) {
        return (0..=row.options.len())
            .map(|i| (i, option.choice_label(i, locale)))
            .collect();
    }
    if !row.options.is_empty() {
        return row
            .options
            .iter()
            .enumerate()
            .map(|(i, value)| (i + 1, pure::choice_title(value, locale)))
            .collect();
    }
    if month_boundary_field(row.field) {
        return MONTH_BOUNDARIES
            .iter()
            .enumerate()
            .map(|(i, value)| (i + 1, locale.label(month_boundary_label(*value))))
            .collect();
    }
    if saved_file_write_text_path::is_encoding_field(row.field) {
        return [false, true]
            .into_iter()
            .map(|utf8| {
                let label = saved_file_write_text_path::encoding_label(utf8);
                (usize::from(utf8), locale.label(label))
            })
            .collect();
    }
    Vec::new()
}

/// A field that can also take a variable or return to Not set, which only the
/// dialog has room for.
fn offers_more(row: &Row) -> bool {
    !row.choices.is_empty()
        || row
            .text_modes
            .as_ref()
            .is_some_and(|mode| mode.clear_focus.is_some())
}

impl BindingForm {
    fn inline_visit(&self) -> Option<(&Visit, &Row)> {
        let visit = self.inline.as_deref()?;
        Some((visit, self.rows.get(visit.row)?))
    }

    /// Text, Integer, Boolean and choice values fit in a field row. A variable
    /// keeps its search, and paths and durations keep their own controls.
    fn fits_inline(&self, index: usize) -> bool {
        let row = &self.rows[index];
        if self.batch.is_some()
            || !self.editing()
            || row.field.role != FieldRole::Input
            || self.path_browse.focus(index, row).is_some()
            || row
                .text_modes
                .as_ref()
                .is_some_and(|mode| mode.mode == TextMode::Variable)
            || row.selected().is_some()
        {
            return false;
        }
        !choices(row, Locale::En).is_empty()
            || row.input.as_ref().is_some_and(LiteralEditor::fits_a_row)
    }
}

impl Studio {
    /// The open row and its text input, when it is a text field.
    fn inline_field(&self) -> Option<(&FocusHandle, Option<&Entity<TextInput>>)> {
        match &self.picker.as_ref()?.phase {
            Phase::Bindings(form) => {
                let (visit, row) = form.inline_visit()?;
                Some((&visit.scope, row.literal()))
            }
            Phase::Loop(form) => form.inline_field(),
            _ => None,
        }
    }

    pub(in crate::studio) fn editing_inline(&self) -> bool {
        self.inline_field().is_some()
    }

    fn inline_unchanged(&self, cx: &App) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|picker| match &picker.phase {
                Phase::Bindings(form) => {
                    !form.composing(cx)
                        && form
                            .inline_visit()
                            .is_some_and(|(visit, row)| !visit.held.differs(row, cx))
                }
                Phase::Loop(form) => form.inline_field().is_some() && form.unchanged(cx),
                _ => false,
            })
    }

    /// An open field holds a value that no command has taken yet.
    pub(in crate::studio) fn inline_changed(&self, cx: &App) -> bool {
        self.editing_inline() && !self.inline_unchanged(cx)
    }

    /// Open a field from its own Properties row: in place when it holds a plain
    /// value, otherwise in the dialog.
    pub(super) fn open_property_field(
        &mut self,
        entry: &'static Entry,
        mode: FormMode,
        field: &'static Field,
        scope: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_step_form(window, cx);
        if self.picker.is_some() {
            return;
        }
        if matches!(mode, FormMode::All) {
            let Some(index) = entry.fields().position(|own| std::ptr::eq(own, field)) else {
                return;
            };
            self.edit_all_at(entry, index, window, cx);
        } else {
            self.edit_fields(entry, mode, scope.clone(), window, cx);
        }
        self.host_inline(field, scope, window, cx);
    }

    fn host_inline(
        &mut self,
        field: &'static Field,
        scope: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !scope.is_rendered(window) || !self.show_panel(Panel::Properties, window) {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &mut self.picker
        else {
            return;
        };
        // One key can name both an input and an output.
        let Some(index) = form
            .rows
            .iter()
            .position(|row| row.field.role == field.role && row.field.key == field.key)
            .filter(|&index| form.fits_inline(index))
        else {
            return;
        };
        let row = &mut form.rows[index];
        // An unset optional Text opens as an empty value. Leaving it empty is
        // no change, so it stays unset.
        let mut unset = false;
        if let Some(mode) = &mut row.text_modes {
            unset = mode.mode == TextMode::Unset;
            mode.mode = TextMode::Value;
        }
        let watch = Self::watch_inline(&scope, row.literal(), window, cx);
        let visit = Visit {
            row: index,
            scope,
            held: saved_values::Held::of(row, cx),
            unset,
            options: choices(row, Locale::En)
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
            variable: cx.focus_handle(),
            _watch: watch,
        };
        window.focus(&visit.focus(row, cx), cx);
        form.inline = Some(Box::new(visit));
        // The last field's place says nothing about this one.
        self.inline_bounds.set(None);
        self.reveal_inline(window, cx);
        cx.notify();
    }

    /// Whatever moves the focus away, the field is saved, and typing drops the
    /// reason of the last refusal.
    pub(in crate::studio) fn watch_inline(
        scope: &FocusHandle,
        input: Option<&Entity<TextInput>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Subscription> {
        let mut watch = vec![cx.on_focus_out(scope, window, |s, _, w, c| {
            // Assistive technology can move focus without a key or a click.
            if !w.is_window_active() || !s.editing_inline() {
                return;
            }
            let next = w.focused(c);
            if s.leave_inline(w, c)
                && let Some(next) = next
            {
                w.focus(&next, c);
            }
        })];
        if let Some(input) = input {
            input.update(cx, |input, cx| input.fit_field_row(true, cx));
            let mut prior = input.read(cx).value().to_owned();
            watch.push(cx.observe_in(input, window, move |s, input, w, c| {
                let input = input.read(c);
                if input.is_composing() || input.value() == prior {
                    return;
                }
                let opens_variable = prior.is_empty() && input.value() == "{";
                input.value().clone_into(&mut prior);
                if let Some(picker) = &mut s.picker {
                    picker.error = None;
                }
                if opens_variable {
                    s.inline_to_variable(w, c);
                }
                c.notify();
            }));
        }
        watch
    }

    /// Close the field, committing what changed. False means that its value was
    /// refused: the field is still open and holds its text and the reason.
    pub(in crate::studio) fn leave_inline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.keep_step_form(window, cx) {
            return false;
        }
        let Some((_, input)) = self.inline_field() else {
            return true;
        };
        // Leaving ends a composition with the text it shows, as any field does.
        if let Some(input) = input.cloned()
            && input.read(cx).is_composing()
        {
            input.update(cx, |input, cx| input.unmark_text(window, cx));
        }
        self.submit(window, cx);
        !self.editing_inline()
    }

    /// An untouched field closes without validation or an edit.
    pub(in crate::studio) fn close_unchanged_inline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let unchanged = self.inline_unchanged(cx);
        if unchanged {
            self.close_picker(window, cx);
        }
        unchanged
    }

    /// After a refusal: stay in the field, unless another field of the same
    /// step is the one to repair.
    pub(in crate::studio) fn settle_refused_inline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let Some((visit, row)) = form.inline_visit() else {
            return;
        };
        let elsewhere = form
            .rows
            .iter()
            .enumerate()
            .any(|(i, row)| i != visit.row && BindingForm::row_has_focus(row, window, cx));
        if elsewhere {
            form.inline = None;
            form.reveal_focus(window, cx);
        } else {
            window.focus(&visit.focus(row, cx), cx);
            self.reveal_inline(window, cx);
        }
    }

    /// Show the refused field and its reason, also after the user scrolled
    /// away. The reason is only laid out in the next frame.
    pub(in crate::studio) fn reveal_inline(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |s, w, c| {
            s.scroll_to_inline(w);
            c.on_next_frame(w, |s, w, _| s.scroll_to_inline(w));
            c.notify();
        });
    }

    fn scroll_to_inline(&self, window: &mut Window) {
        if self.editing_inline()
            && let Some(mut target) = self.inline_bounds.get()
        {
            // The name above the field comes along, or a short window shows a
            // value nobody can place.
            let name = px(field_anatomy::HEADING_REACH);
            target.origin.y -= name;
            target.size.height += name;
            self.scroll_properties_to(target, window);
        }
    }

    /// Tab and Shift+Tab leave from the edge of the field, so the ordinary
    /// traversal continues with the neighbour the user expects.
    pub(in crate::studio) fn leave_inline_by_tab(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((scope, input)) = self.inline_field() else {
            return true;
        };
        let edge = match input {
            Some(input) if !backward => input.focus_handle(cx),
            _ => scope.clone(),
        };
        if !self.leave_inline(window, cx) {
            return false;
        }
        window.focus(&edge, cx);
        true
    }

    /// The staged field continues in the dialog when its row is not on screen,
    /// for example after the window became too narrow for the panel.
    pub(in crate::studio) fn reconcile_inline(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_inline() && !self.show_panel(Panel::Properties, window) {
            self.continue_inline_in_dialog(window, cx);
        }
    }

    /// Hand the open field to the dialog with its staged value.
    pub(crate) fn continue_inline_in_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = match self.picker.as_mut().map(|picker| &mut picker.phase) {
            Some(Phase::Bindings(form)) => form,
            Some(Phase::Loop(form)) => return form.continue_in_dialog(window, cx),
            _ => return,
        };
        let Some(visit) = form.inline.take() else {
            return;
        };
        let row = &mut form.rows[visit.row];
        if visit.unset
            && !visit.held.differs(row, cx)
            && let Some(mode) = &mut row.text_modes
        {
            mode.mode = TextMode::Unset;
        }
        if let Some(input) = &row.input {
            input
                .entity()
                .update(cx, |input, cx| input.fit_field_row(false, cx));
        }
        let focus = match row.literal() {
            Some(input) => input.focus_handle(cx),
            None => row.focus.clone(),
        };
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    /// Switch from a value to a variable. Nothing is written until Apply.
    fn inline_to_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Picker {
            phase: Phase::Bindings(form),
            error,
            ..
        }) = &mut self.picker
        else {
            return;
        };
        if form.composing(cx) {
            return;
        }
        let Some(row) = form
            .inline
            .as_ref()
            .map(|visit| visit.row)
            .and_then(|index| form.rows.get_mut(index))
            .filter(|row| offers_more(row))
        else {
            return;
        };
        let variables = !row.choices.is_empty();
        if variables
            && let Some(input) = row.literal().cloned()
            && input.read(cx).value() == "{"
        {
            input.update(cx, |input, cx| input.restore_value("", window, cx));
        }
        *error = None;
        self.continue_inline_in_dialog(window, cx);
        if !variables {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &mut self.picker
        else {
            return;
        };
        let Some(index) = form
            .rows
            .iter()
            .position(|row| BindingForm::row_has_focus(row, window, cx))
        else {
            return;
        };
        let row = &mut form.rows[index];
        if let Some(mode) = &mut row.text_modes {
            mode.choose_mode(TextMode::Variable, true);
        } else {
            row.index = row.options.len() + 1;
        }
        let focus = row.variable_focus().unwrap_or(&row.focus).clone();
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
    }

    fn stage_inline_choice(
        &mut self,
        at: usize,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let focus = match &mut picker.phase {
            Phase::Bindings(form) => {
                let Some(visit) = &form.inline else {
                    return;
                };
                let row = &mut form.rows[visit.row];
                let staged = choices(row, Locale::En).get(at).map(|(index, _)| *index);
                let (Some(index), Some(focus)) = (staged, visit.options.get(at)) else {
                    return;
                };
                row.index = index;
                focus.clone()
            }
            Phase::Loop(form) => match form.choose_at(at) {
                Some(focus) => focus,
                None => return,
            },
            _ => return,
        };
        picker.error = None;
        window.focus(&focus, cx);
        if commit {
            self.submit(window, cx);
        }
        cx.notify();
    }

    /// A press outside the field commits it first, then does what it was aimed
    /// at. A refused value keeps the press, so nothing happens behind it.
    fn press_outside_inline(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing_inline() {
            return;
        }
        if self.leave_inline(window, cx) {
            self.inline_left = Some(event.position);
        } else {
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    /// The control under a press that has just closed another field. Committing
    /// repaints the panel under the pointer, so the release may no longer be a
    /// click on the same control: open it from the press instead.
    pub(in crate::studio) fn follow_inline_press(
        &self,
        control: Stateful<Div>,
        open: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        control.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, event: &gpui::MouseDownEvent, w, c| {
                s.inline_followed = None;
                if s.inline_left.take() == Some(event.position) {
                    s.inline_followed = Some(event.position);
                    let open = open.clone();
                    c.defer_in(w, move |s, w, c| open(s, w, c));
                }
            }),
        )
    }

    /// Whether this click is the release of a press that was already followed.
    pub(in crate::studio) fn press_followed(&mut self, event: &gpui::ClickEvent) -> bool {
        let followed = self.inline_followed.take();
        matches!(event, gpui::ClickEvent::Mouse(click) if followed == Some(click.down.position))
    }

    /// The editor that takes the place of a Properties row's control.
    pub(super) fn inline_editor(
        &self,
        slot: usize,
        name: &'static str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Phase::Bindings(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        let (visit, row) = form.inline_visit()?;
        if self.file_focus.get(slot) != Some(&visit.scope) {
            return None;
        }
        let locale = self.locale;
        let control = match row.literal() {
            Some(input) => div().flex_1().min_w_0().child(input.clone()),
            None => {
                let choices = choices(row, locale);
                let current = choices.iter().position(|(index, _)| *index == row.index);
                let options = choices
                    .into_iter()
                    .zip(&visit.options)
                    .map(|((_, label), focus)| (label.into(), focus.clone()))
                    .collect();
                self.inline_choices((slot, name), options, current, None, theme, cx)
            }
        };
        let mut line = div().flex().items_start().gap_1().min_w_0().child(control);
        if offers_more(row) {
            let (label, icon) = if row.choices.is_empty() {
                (Msg::Source("More options", "Tùy chọn khác"), Icon::Right)
            } else {
                (
                    Msg::Source("Use a data item", "Dùng mục dữ liệu"),
                    Icon::Variable,
                )
            };
            let label = locale.label(label);
            line = line
                .child(
                    button(theme, ("field-use-variable", slot))
                        .debug_selector(move || format!("field-use-variable-{slot}"))
                        // Out of the Tab ring: Tab still walks from field to field.
                        .tab_stop(false)
                        .track_focus(&visit.variable)
                        .size(px(metrics::BUTTON))
                        .justify_center()
                        .aria_label(format!("{label}: {name}"))
                        .aria_keyshortcuts("Alt+B")
                        .tooltip(super::super::commands::tip(
                            theme,
                            &format!("{label} (Alt+B)"),
                        ))
                        .child(icon.glyph(theme.ink))
                        .key_context("ActivateChoice")
                        .on_action(cx.listener(|s, _: &ActivateChoice, w, c| {
                            c.stop_propagation();
                            s.inline_to_variable(w, c);
                        }))
                        .on_click(cx.listener(|s, _, w, c| s.inline_to_variable(w, c))),
                )
                .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, c| {
                    if event.keystroke.key == "b"
                        && event.keystroke.modifiers == gpui::Modifiers::alt()
                    {
                        w.prevent_default();
                        c.stop_propagation();
                        if !event.is_held {
                            s.inline_to_variable(w, c);
                        }
                    }
                }));
        }
        Some(
            self.inline_frame(slot, name, line, theme, cx)?
                .anchor_scroll(Some(self.binding_scroll.fields[slot].clone()))
                .into_any_element(),
        )
    }

    /// What every open row shares: its keys, how it is left, and its reason.
    pub(in crate::studio) fn inline_frame(
        &self,
        slot: usize,
        name: &'static str,
        control: Div,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (scope, input) = self.inline_field()?;
        let guidance = if input.is_some() {
            Msg::Source(
                "Enter or leaving the field saves. Escape restores.",
                "Nhấn Enter hoặc rời trường để lưu. Nhấn Escape để khôi phục.",
            )
        } else {
            Msg::Source(
                "Arrow keys choose. Enter or leaving the field saves. Escape restores.",
                "Dùng phím mũi tên để chọn. Nhấn Enter hoặc rời trường để lưu. Nhấn Escape để khôi phục.",
            )
        };
        let error = self.picker.as_ref().and_then(|picker| picker.error);
        let bounds = Rc::clone(&self.inline_bounds);
        Some(
            div()
                .id(("field-inline", slot))
                .debug_selector(move || format!("field-inline-{slot}"))
                .role(Role::Group)
                .aria_label(name)
                .aria_description(self.locale.label(guidance))
                .track_focus(scope)
                // The dialog's own contexts: Enter submits, canvas keys stay out.
                .key_context("ActionPicker ActionConfiguration")
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .min_w_0()
                // A press beside the text keeps the caret where it is.
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .on_mouse_down_out(
                    cx.listener(|s, event, w, c| s.press_outside_inline(event, w, c)),
                )
                .relative()
                .child(
                    canvas(
                        move |current, _, _| bounds.set(Some(current)),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(control)
                .children(error.map(|error| {
                    div()
                        .id(("field-inline-error", slot))
                        .debug_selector(move || format!("field-inline-error-{slot}"))
                        .role(Role::Alert)
                        .aria_label(error)
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.danger))
                        .child(error)
                })),
        )
    }

    /// A small closed set, all of it visible, or a list that scrolls with
    /// `scroll`. Arrows stage, Enter saves.
    pub(in crate::studio) fn inline_choices(
        &self,
        (slot, name): (usize, &'static str),
        options: Vec<(SharedString, FocusHandle)>,
        current: Option<usize>,
        scroll: Option<&ScrollHandle>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let count = options.len();
        let handles: Vec<_> = options.iter().map(|(_, focus)| focus.clone()).collect();
        div().flex_1().min_w_0().child(
            div()
                .id(("field-inline-choices", slot))
                .role(Role::RadioGroup)
                .aria_label(name)
                .flex()
                .flex_col()
                .min_w_0()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.control_outline))
                .bg(rgb(theme.canvas))
                .when_some(scroll, |list, scroll| {
                    list.max_h(px(5. * metrics::BUTTON))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                })
                .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                    if event.keystroke.modifiers != gpui::Modifiers::none() || count == 0 {
                        return;
                    }
                    let (at, commit) = match event.keystroke.key.as_str() {
                        "down" | "right" => (current.map_or(0, |at| (at + 1) % count), false),
                        "up" | "left" => (
                            current.map_or(count - 1, |at| (at + count - 1) % count),
                            false,
                        ),
                        "home" => (0, false),
                        "end" => (count - 1, false),
                        "enter" | "space" => {
                            match handles.iter().position(|option| option.is_focused(w)) {
                                Some(at) => (at, true),
                                None => return,
                            }
                        }
                        _ => return,
                    };
                    w.prevent_default();
                    c.stop_propagation();
                    s.stage_inline_choice(at, commit, w, c);
                }))
                .children(options.into_iter().enumerate().map(|(at, (label, focus))| {
                    let chosen = current == Some(at);
                    div()
                        .id(("field-inline-choice", at))
                        .debug_selector(move || format!("field-inline-choice-{slot}-{at}"))
                        .role(Role::RadioButton)
                        .aria_label(label.clone())
                        .aria_toggled(toggled(chosen))
                        .track_focus(&focus)
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .flex_none()
                        .h(px(metrics::BUTTON))
                        .px_2()
                        .rounded(px(metrics::CONTROL_RADIUS))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .cursor_pointer()
                        .when(chosen, |option| option.bg(rgb(theme.selection)))
                        .hover(move |style| style.bg(rgb(theme.hover)))
                        .focus(move |style| theme.focus_ring(style))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .when(chosen, |option| {
                            option.child(Icon::Check.glyph(theme.accent))
                        })
                        // Enter and Space are handled once, by the group.
                        .on_click(cx.listener(move |s, event, w, c| {
                            if !matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                s.stage_inline_choice(at, true, w, c);
                            }
                        }))
                })),
        )
    }
}
