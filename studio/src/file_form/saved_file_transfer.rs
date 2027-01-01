//! Saved Copy/Move path authoring only. No path resolution or external effect.
use super::*;

pub(super) fn field(entry: &Entry, field: &Field) -> Option<&'static Field> {
    if !entry.file_transfer_insert() {
        return None;
    }
    let [source, destination, _, _] = file_transfer_authoring_fields(entry.id, entry.version)?;
    [source, destination]
        .into_iter()
        .find(|canonical| std::ptr::eq(*canonical, field))
}

fn current<'a>(draft: &'a Draft, entry: &Entry) -> Option<&'a Bindings> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if !crate::catalog::registered_entry(action.id(), action.version())
        .is_some_and(|canonical| std::ptr::eq(canonical, entry))
        || !entry.file_transfer_insert()
    {
        return None;
    }
    let fields = file_transfer_authoring_fields(entry.id, entry.version)?;
    let factory = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    })
    .ok()?;
    factory.prepare_file_transfer_insertion(
        fields,
        node.bindings().clone(),
        draft.document().variables(),
    )?;
    Some(node.bindings())
}

pub(super) fn editable(draft: &Draft, entry: &Entry, requested: &Field) -> bool {
    field(entry, requested).is_some() && current(draft, entry).is_some()
}

pub(super) fn choice_allowed(draft: &Draft, entry: &Entry, requested: &Field, id: &Id) -> bool {
    let Some(field) = field(entry, requested) else {
        return false;
    };
    let Some(saved) = current(draft, entry) else {
        return false;
    };
    let other = if field.key == "source" {
        "destination"
    } else {
        "source"
    };
    !matches!(saved.inputs.get(other), Some(Input::Variable(other)) if other == id)
        && saved.outputs.get("file") != Some(id)
        && present(ActionIdentity {
            id: entry.id,
            version: entry.version,
        })
        .is_ok_and(|factory| {
            factory
                .selected_declared_reference(field, draft.document().variables(), id)
                .is_some()
        })
}

pub(super) fn apply(
    form: &BindingForm,
    draft: &mut Draft,
    document_session: &Rc<()>,
    locale: Locale,
    window: &mut Window,
    cx: &mut Context<Studio>,
) -> Result<bool, &'static str> {
    let stale = locale.label(Msg::FormStale);
    let ([row], Some(edit), Some(pin)) = (form.rows.as_slice(), &form.edit, &form.saved_field_pin)
    else {
        return Err(stale);
    };
    if !window.is_window_active()
        || !pin.matches_draft(document_session, draft)
        || draft.binding_target().as_ref() != Some(edit)
        || !editable(draft, form.entry, row.field)
    {
        return Err(stale);
    }
    let change = form.checked_change(0, locale, window, cx)?;
    let Change::Input {
        key,
        value: Some(value),
    } = &change
    else {
        return Err(stale);
    };
    if key != row.field.key {
        return Err(stale);
    }
    let mut bindings = current(draft, form.entry).ok_or(stale)?.clone();
    bindings.inputs.insert(key.clone(), value.clone());
    let invalid = locale.label(Msg::Source(
        "Choose a nonblank, distinct FilePath or compatible workflow input.",
        "Chọn FilePath không trống, khác biệt hoặc đầu vào quy trình tương thích.",
    ));
    let fields = file_transfer_authoring_fields(form.entry.id, form.entry.version).ok_or(stale)?;
    if present(ActionIdentity {
        id: form.entry.id,
        version: form.entry.version,
    })
    .ok()
    .and_then(|factory| {
        factory.prepare_file_transfer_insertion(fields, bindings, draft.document().variables())
    })
    .is_none()
    {
        form.focus_refused_row(0, window, cx);
        return Err(invalid);
    }
    draft
        .set_saved_file_transfer_input(edit, form.entry.id, form.entry.version, change)
        .map_err(|error| locale.label(error))
}

impl Studio {
    pub(in crate::studio) fn saved_file_transfer_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let entry = crate::catalog::registered_entry(action.id(), action.version())?;
        let saved = current(draft, entry)?;
        let [source, destination, _, output] =
            file_transfer_authoring_fields(entry.id, entry.version)?;
        let factory = present(ActionIdentity {
            id: entry.id,
            version: entry.version,
        })
        .ok()?;
        let result = factory.selected_writable_destination(
            output,
            draft.document().variables(),
            saved.outputs.get(output.key)?,
        )?;
        let names = name_counts(draft.document().variables());
        let mut panel = div().flex().flex_col().gap_2().child(Self::property_value(
            execution_status(action, self.locale),
            theme,
        ));
        for (slot, (field, selector)) in [
            (source, "file-transfer-saved-source"),
            (destination, "file-transfer-saved-destination"),
        ]
        .into_iter()
        .enumerate()
        {
            let mode = match saved.inputs.get(field.key)? {
                Input::FilePath(_) => Msg::EaModeValue,
                Input::Variable(_) => Msg::EaModeVariable,
                _ => return None,
            };
            panel = panel
                .child(Self::property_value(
                    &binding_choice_label(
                        form_label(entry, field, self.locale),
                        self.locale.label(mode),
                        None,
                    ),
                    theme,
                ))
                .children(self.pinned_saved_field_button(
                    draft,
                    (entry, field),
                    selector,
                    slot,
                    theme,
                    cx,
                ));
        }
        let caption = binding_choice_label(
            form_label(entry, output, self.locale),
            &variable_label(result, &names),
            binding_relationship(result, output, self.locale),
        );
        Some(
            panel
                .child(Self::property_value(&caption, theme))
                .child(Self::property_value(
                    self.locale.label(Msg::Source(
                        "Collision policy · Fail",
                        "Chính sách xung đột · Báo lỗi",
                    )),
                    theme,
                ))
                .into_any_element(),
        )
    }
}
