//! Existing File List FolderPath and optional Pattern saved authoring. Never lists a folder.
use super::*;

pub(super) fn field(entry: &Entry, requested: &Field) -> Option<&'static Field> {
    if !entry.file_list_insert() {
        return None;
    }
    let [folder, pattern, _] = crate::catalog::file_list_authoring_fields()?;
    [folder, pattern]
        .into_iter()
        .find(|canonical| std::ptr::eq(*canonical, requested))
}

fn current<'a>(draft: &'a Draft, entry: &Entry) -> Option<&'a Bindings> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if !entry.file_list_insert()
        || !crate::catalog::registered_entry(action.id(), action.version())
            .is_some_and(|canonical| std::ptr::eq(canonical, entry))
    {
        return None;
    }
    let fields = crate::catalog::file_list_authoring_fields()?;
    present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    })
    .ok()?
    .prepare_file_list_insertion(
        fields,
        node.bindings().clone(),
        draft.document().variables(),
    )?;
    Some(node.bindings())
}

pub(super) fn editable(draft: &Draft, entry: &Entry, requested: &Field) -> bool {
    field(entry, requested).is_some() && current(draft, entry).is_some()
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
    let Change::Input { key, value } = &change else {
        return Err(stale);
    };
    if key != row.field.key
        || !match (key.as_str(), value) {
            ("folder", Some(Input::FolderPath(raw))) => !raw.trim().is_empty(),
            ("folder", Some(Input::Variable(_)))
            | ("pattern", None | Some(Input::Text(_) | Input::Variable(_))) => true,
            _ => false,
        }
    {
        return Err(stale);
    }
    let mut bindings = current(draft, form.entry).ok_or(stale)?.clone();
    if let Some(value) = value {
        bindings.inputs.insert(key.clone(), value.clone());
    } else {
        bindings.inputs.remove(key);
    }
    let fields = crate::catalog::file_list_authoring_fields().ok_or(stale)?;
    present(ActionIdentity {
        id: form.entry.id,
        version: form.entry.version,
    })
    .ok()
    .and_then(|factory| {
        factory.prepare_file_list_insertion(fields, bindings, draft.document().variables())
    })
    .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
    draft
        .set_saved_file_list_input(edit, change)
        .map_err(|error| locale.label(error))
}

impl Studio {
    pub(in crate::studio) fn saved_file_list_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let entry = crate::catalog::registered_entry(action.id(), action.version())?;
        let saved = current(draft, entry)?;
        let [folder, pattern, files] = crate::catalog::file_list_authoring_fields()?;
        let factory = present(ActionIdentity {
            id: entry.id,
            version: entry.version,
        })
        .ok()?;
        let result = factory.selected_writable_destination(
            files,
            draft.document().variables(),
            saved.outputs.get(files.key)?,
        )?;
        let folder_mode = match saved.inputs.get(folder.key)? {
            Input::FolderPath(_) => Msg::EaModeValue,
            Input::Variable(_) => Msg::EaModeVariable,
            _ => return None,
        };
        let pattern_mode = match saved.inputs.get(pattern.key) {
            None => Msg::NotSet,
            Some(Input::Text(_)) => Msg::EaModeValue,
            Some(Input::Variable(_)) => Msg::EaModeVariable,
            _ => return None,
        };
        let names = name_counts(draft.document().variables());
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::property_value(
                    execution_status(action, self.locale),
                    theme,
                ))
                .child(Self::property_value(
                    &binding_choice_label(
                        form_label(entry, folder, self.locale),
                        self.locale.label(folder_mode),
                        None,
                    ),
                    theme,
                ))
                .children(self.pinned_saved_field_button(
                    draft,
                    (entry, folder),
                    "file-list-saved-folder",
                    0,
                    theme,
                    cx,
                ))
                .child(Self::property_value(
                    &binding_choice_label(
                        form_label(entry, pattern, self.locale),
                        self.locale.label(pattern_mode),
                        None,
                    ),
                    theme,
                ))
                .children(self.pinned_saved_field_button(
                    draft,
                    (entry, pattern),
                    "file-list-saved-pattern",
                    1,
                    theme,
                    cx,
                ))
                .child(Self::property_value(
                    &binding_choice_label(
                        form_label(entry, files, self.locale),
                        &variable_label(result, &names),
                        binding_relationship(result, files, self.locale),
                    ),
                    theme,
                ))
                .into_any_element(),
        )
    }
}
