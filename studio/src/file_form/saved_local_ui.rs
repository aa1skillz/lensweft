//! Exact V35 saved-output Local host for the lower closed six-profile query.
use super::*;

pub(super) struct SavedLocal {
    pub active: bool,
    pub name: Entity<TextInput>,
    pub toggle: FocusHandle,
    pub declaration: Variable,
    pin: DraftPin,
}

impl SavedLocal {
    pub(super) fn new(
        entry: &'static Entry,
        field: &'static Field,
        edit: &BindingTarget,
        draft: &Draft,
        session: &Rc<()>,
        presentation: (Theme, Locale),
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        let (theme, locale) = presentation;
        let ty = lensweft_editor::saved_local_output_type(
            entry.id,
            entry.version,
            &field.role,
            field.key,
        )?;
        if draft.binding_target().as_ref() != Some(edit)
            || !entry
                .fields()
                .any(|canonical| std::ptr::eq(canonical, field))
            || !matches!(draft.selected_node(), Some(Node::Action {action,..})
                if binding_entry(action).is_some_and(|live| std::ptr::eq(live,entry)))
        {
            return None;
        }
        Some(Self {
            active: false,
            name: cx.new(|cx| {
                TextInput::single_line(
                    theme,
                    "",
                    locale.label(Msg::Source(
                        "Local data item name",
                        "Tên mục dữ liệu cục bộ",
                    )),
                    cx,
                )
            }),
            toggle: cx.focus_handle().tab_stop(true),
            declaration: draft.local_variable(draft.document().revision(), "", ty),
            pin: DraftPin::for_draft(session, draft),
        })
    }

    pub(super) fn current(
        &self,
        entry: &Entry,
        field: &Field,
        edit: &BindingTarget,
        draft: &Draft,
        session: &Rc<()>,
    ) -> bool {
        self.pin.matches_draft(session, draft)
            && draft.binding_target().as_ref() == Some(edit)
            && matches!(draft.selected_node(), Some(Node::Action { action,.. })
                if binding_entry(action).is_some_and(|live| std::ptr::eq(live,entry)))
            && entry
                .fields()
                .any(|canonical| std::ptr::eq(canonical, field))
            && lensweft_editor::saved_local_output_type(
                entry.id,
                entry.version,
                &field.role,
                field.key,
            ) == Some(self.declaration.ty)
    }
}

impl Studio {
    fn switch_saved_local(
        &mut self,
        painted: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_busy || !window.is_window_active() || !painted.is_rendered(window) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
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
        let ([row], Some(edit), Some(local)) =
            (form.rows.as_slice(), &form.edit, &mut form.saved_local)
        else {
            return;
        };
        if local.toggle != *painted
            || !local.current(form.entry, row.field, edit, draft, &self.document_session)
        {
            return;
        }
        local.active = !local.active;
        let focus = if local.active {
            local.name.focus_handle(cx)
        } else {
            row.focus.clone()
        };
        *error = None;
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }

    pub(super) fn saved_local_toggle(
        &self,
        local: &SavedLocal,
        theme: Theme,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ty = local.declaration.ty;
        let label: SharedString = match (local.active, locale) {
            (true, _) => locale
                .label(Msg::Source(
                    "Use existing data item",
                    "Dùng mục dữ liệu có sẵn",
                ))
                .into(),
            (false, Locale::En) => format!("Create local {ty:?} data item").into(),
            (false, Locale::Vi) => format!("Tạo mục dữ liệu {ty:?} cục bộ").into(),
        };
        let painted = local.toggle.clone();
        let keyboard = painted.clone();
        button(theme, &local.toggle)
            .debug_selector(|| "saved-local-toggle".into())
            .track_focus(&local.toggle)
            .key_context("ActivateChoice")
            .aria_label(label.clone())
            .aria_expanded(local.active)
            .px_2()
            .child(Icon::Variable.glyph(theme.accent))
            .child(label)
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                if keyboard.is_focused(w) {
                    s.switch_saved_local(&keyboard, w, c);
                }
            }))
            .on_click(cx.listener(move |s, _, w, c| s.switch_saved_local(&painted, w, c)))
    }
}
