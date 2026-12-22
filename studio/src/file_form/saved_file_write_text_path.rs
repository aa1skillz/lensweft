//! Already-authored File Write Text v1 Path, Text, Encoding and File result. Never open or write it.
use super::*;
use lensweft_editor::{FILE_WRITE_TEXT_ID, file_write_text_authoring_fields};
use std::sync::LazyLock;

// Private Properties entry; do not enroll this action or add an insertion mode.
static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(FILE_WRITE_TEXT_ID, Group::File, false));

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(file_write_text_authoring_fields()?[0])
}

fn exact_declaration<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let mut matching = variables.iter().filter(|variable| &variable.id == id);
    let only = matching.next()?;
    if matching.next().is_some() {
        return None;
    }
    only.validate_reference(field).ok()?;
    Some(only)
}

pub(super) const OUTPUT_LABEL: Msg =
    Msg::Source("Result FilePath variable", "Biến FilePath kết quả");

pub(super) fn output_field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(file_write_text_authoring_fields()?[4])
}

struct Current<'a> {
    source_id: Option<&'a Id>,
    path: &'static Field,
    output: &'static Field,
    destination: &'a Variable,
}

fn current(draft: &Draft) -> Option<Current<'_>> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != (FILE_WRITE_TEXT_ID, 1) {
        return None;
    }
    let [path, _, _, _, output] = file_write_text_authoring_fields()?;
    // The incumbent Catalog Action already owns the complete policy/type
    // validation. Do not copy its write policy or infer missing fields here.
    let source_id = match node.bindings().inputs.get(path.key)? {
        Input::Variable(id) => Some(id),
        _ => None,
    };
    let destination = exact_declaration(
        output,
        draft.document().variables(),
        node.bindings().outputs.get(output.key)?,
    )?;
    Some(Current {
        path,
        source_id,
        output,
        destination,
    })
}

/// Full saved edit exposes only the four previously supported operands.
pub(super) fn all_fields(entry: &Entry) -> Option<[&'static Field; 4]> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    let [path, text, _, encoding, output] = file_write_text_authoring_fields()?;
    Some([path, text, encoding, output])
}

pub(super) fn all_current(draft: &Draft, entry: &Entry) -> bool {
    all_fields(entry).is_some()
        && current(draft).is_some()
        && text_operand(draft).is_some()
        && encoding_state(draft).is_some()
}

/// All changes are collected into a detached candidate. The incumbent policy
/// is retained, not edited or synthesized. Final cross-field validation and
/// one canonical Editor transaction own the commit and wire capacity.
pub(super) fn prepare_all(
    form: &BindingForm,
    draft: &mut Draft,
    document_session: &Rc<()>,
    locale: Locale,
    window: &mut Window,
    cx: &mut Context<Studio>,
) -> Result<bool, &'static str> {
    let stale = locale.label(Msg::FormStale);
    let fields = all_fields(form.entry).ok_or(stale)?;
    let (Some(pin), Some(edit)) = (&form.saved_field_pin, &form.edit) else {
        return Err(stale);
    };
    if !window.is_window_active()
        || !pin.matches_draft(document_session, draft)
        || draft.binding_target().as_ref() != Some(edit)
        || !all_current(draft, form.entry)
        || form.rows.len() != fields.len()
        || !form
            .rows
            .iter()
            .zip(fields)
            .all(|(row, field)| std::ptr::eq(row.field, field))
    {
        return Err(stale);
    }
    let Some(Node::Action {
        action: Action::Catalog(step),
        ..
    }) = draft.selected_node()
    else {
        return Err(stale);
    };
    let mut bindings = step.bindings().clone();
    for (i, field) in fields.into_iter().enumerate() {
        let change = form.checked_change(i, locale, window, cx)?;
        match change {
            Change::Input { key, value } if field.role == FieldRole::Input && key == field.key => {
                if let Some(value) = value {
                    bindings.inputs.insert(key, value);
                } else if field.required {
                    return Err(stale);
                } else {
                    bindings.inputs.remove(&key);
                }
            }
            Change::Output {
                key,
                value: Some(id),
            } if field.role == FieldRole::Output && key == field.key => {
                bindings.outputs.insert(key, id);
            }
            _ => return Err(stale),
        }
    }
    let [path, text, collision, encoding, output] =
        file_write_text_authoring_fields().ok_or(stale)?;
    if matches!((bindings.inputs.get(path.key), bindings.outputs.get(output.key)),
        (Some(Input::Variable(input)), Some(output)) if input == output)
    {
        form.focus_refused_row(3, window, cx);
        return Err(locale.label(Msg::Source(
            "Source and destination must differ.",
            "Nguồn và đích phải khác nhau.",
        )));
    }
    let factory = present(ActionIdentity {
        id: FILE_WRITE_TEXT_ID,
        version: 1,
    })
    .map_err(|_| stale)?;
    let action = factory
        .prepare_file_write_text_insertion(
            [path, text, collision, encoding, output],
            bindings,
            draft.document().variables(),
        )
        .ok_or_else(|| locale.label(Msg::BindingUnavailable))?;
    draft
        .set_saved_file_write_text_all(edit, action)
        .map_err(|error| locale.label(error))
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    Some((&*ENTRY, current(draft)?.path))
}

pub(super) fn editable_output(draft: &Draft) -> Option<&'static Field> {
    let saved = current(draft)?;
    if saved.source_id == Some(&saved.destination.id) {
        return None;
    }
    let variables = draft.document().variables();
    variables
        .iter()
        .any(|variable| {
            variable.id != saved.destination.id
                && saved.source_id != Some(&variable.id)
                && exact_declaration(saved.output, variables, &variable.id).is_some()
        })
        .then_some(saved.output)
}

pub(super) fn accepts_output(draft: &Draft, field: &Field, id: &Id) -> bool {
    let Some(saved) = current(draft) else {
        return false;
    };
    std::ptr::eq(saved.output, field)
        && saved.source_id != Some(id)
        && exact_declaration(field, draft.document().variables(), id).is_some()
}

pub(super) const TEXT_LABEL: Msg = Msg::Source("File text", "Nội dung tệp");

pub(super) fn text_field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(file_write_text_authoring_fields()?[1])
}

fn text_operand(draft: &Draft) -> Option<(&'static Field, &Input)> {
    current(draft)?;
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    let text = text_field_for_entry(&ENTRY)?;
    let binding = node.bindings().inputs.get(text.key)?;
    match binding {
        Input::Text(_) => Some((text, binding)),
        Input::Variable(id) => {
            exact_declaration(text, draft.document().variables(), id)?;
            Some((text, binding))
        }
        _ => None,
    }
}

pub(super) fn editable_text(draft: &Draft) -> Option<&'static Field> {
    Some(text_operand(draft)?.0)
}

pub(super) fn accepts_text(draft: &Draft, field: &Field, value: &Input) -> bool {
    text_operand(draft).is_some_and(|(canonical, _)| std::ptr::eq(field, canonical))
        && match value {
            // Required means present, not nonempty for this exact profile.
            Input::Text(_) => true,
            Input::Variable(id) => {
                exact_declaration(field, draft.document().variables(), id).is_some()
            }
            _ => false,
        }
}

pub(super) fn encoding_field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(file_write_text_authoring_fields()?[3])
}

pub(super) fn is_encoding_field(field: &Field) -> bool {
    encoding_field_for_entry(&ENTRY).is_some_and(|canonical| std::ptr::eq(canonical, field))
}

pub(super) fn encoding_state(draft: &Draft) -> Option<(&'static Field, bool)> {
    current(draft)?;
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    let field = encoding_field_for_entry(&ENTRY)?;
    let explicit = match node.bindings().inputs.get(field.key) {
        None => false,
        Some(Input::Text(value)) if value == lensweft_catalog::FILE_WRITE_TEXT_UTF8 => true,
        _ => return None,
    };
    Some((field, explicit))
}

pub(super) fn encoding_label(explicit: bool) -> Msg {
    if explicit {
        Msg::Source("UTF-8", "UTF-8")
    } else {
        Msg::NotSet
    }
}

pub(super) fn accepts(draft: &Draft, field: &Field, value: &Input) -> bool {
    let Some(saved) = current(draft) else {
        return false;
    };
    std::ptr::eq(saved.path, field)
        && match value {
            Input::FilePath(exact) => !exact.trim().is_empty(),
            Input::Variable(id) => {
                id != &saved.destination.id
                    && exact_declaration(field, draft.document().variables(), id).is_some()
            }
            _ => false,
        }
}

impl Studio {
    pub(in crate::studio) fn saved_file_write_text_path_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let saved = current(draft)?;
        let names = name_counts(draft.document().variables());
        let destination_label = self.locale.label(OUTPUT_LABEL);
        let caption = binding_choice_label(
            destination_label,
            &variable_label(saved.destination, &names),
            binding_relationship(saved.destination, saved.output, self.locale),
        );
        let output_button = editable_output(draft).and_then(|output| {
            self.pinned_saved_field_button(
                draft,
                (&*ENTRY, output),
                "file-write-saved-edit-destination",
                1,
                theme,
                cx,
            )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::property_value(
                    execution_status(action, self.locale),
                    theme,
                ))
                .child(self.pinned_saved_field_button(
                    draft,
                    (&*ENTRY, saved.path),
                    "file-write-saved-edit-path",
                    0,
                    theme,
                    cx,
                )?)
                .child(
                    Self::property_value(&caption, theme)
                        .id("file-write-saved-result-passive")
                        .debug_selector(|| "file-write-saved-result-passive".into()),
                )
                .children(output_button)
                .child(Self::property_value(
                    self.locale.label(Msg::Source(
                        "Collision policy · Fail if destination exists",
                        "Chính sách xung đột · Báo lỗi nếu đích đã tồn tại",
                    )),
                    theme,
                ))
                .children(text_operand(draft).and_then(|(field, value)| {
                    let mode = self.locale.label(match value {
                        Input::Text(_) => Msg::EaModeValue,
                        Input::Variable(_) => Msg::EaModeVariable,
                        _ => return None,
                    });
                    let caption = binding_choice_label(self.locale.label(TEXT_LABEL), mode, None);
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Self::property_value(&caption, theme)
                                    .id("file-write-saved-text-passive")
                                    .debug_selector(|| "file-write-saved-text-passive".into()),
                            )
                            .child(self.pinned_saved_field_button(
                                draft,
                                (&*ENTRY, field),
                                "file-write-saved-edit-text",
                                2,
                                theme,
                                cx,
                            )?),
                    )
                }))
                .children(encoding_state(draft).and_then(|(field, explicit)| {
                    let caption = binding_choice_label(
                        self.locale.label(Msg::FieldEncoding),
                        self.locale.label(encoding_label(explicit)),
                        None,
                    );
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Self::property_value(&caption, theme)
                                    .id("file-write-saved-encoding-passive")
                                    .debug_selector(|| "file-write-saved-encoding-passive".into()),
                            )
                            .child(self.pinned_saved_field_button(
                                draft,
                                (&*ENTRY, field),
                                "file-write-saved-edit-encoding",
                                3,
                                theme,
                                cx,
                            )?),
                    )
                }))
                .children(
                    all_current(draft, &ENTRY)
                        .then(|| draft.binding_target())
                        .flatten()
                        .map(|target| {
                            let pin = Rc::new(DraftPin::for_draft(&self.document_session, draft));
                            let handle = self.edit_all_focus.clone();
                            let opener = handle.clone();
                            let bounds = Rc::clone(&self.edit_all_bounds);
                            button(
                                theme,
                                format!(
                                    "file-write-saved-all-{:p}-{}",
                                    Rc::as_ptr(&pin.session),
                                    pin.revision
                                ),
                            )
                            .debug_selector(|| "file-write-saved-edit-all".into())
                            .track_focus(&handle)
                            .relative()
                            .child(
                                canvas(
                                    move |current, _, _| bounds.set(Some(current.dilate(px(1.)))),
                                    |_, (), _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .aria_label(self.locale.label(Msg::FormEditAllMenu))
                            .child(self.locale.label(Msg::FormEditAllMenu))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    if this.blocked(cx)
                                        || this.binding_lens.is_some()
                                        || this.variables.is_some()
                                        || this.test_panel.is_some()
                                        || this.live_presentation.is_some()
                                        || this.debugger.is_some()
                                        || !this.show_panel(Panel::Properties, window)
                                        || !opener.is_rendered(window)
                                        || !pin.matches(this)
                                        || this
                                            .document
                                            .editable()
                                            .and_then(Draft::binding_target)
                                            .as_ref()
                                            != Some(&target)
                                    {
                                        return;
                                    }
                                    this.edit_fields(
                                        &ENTRY,
                                        FormMode::All,
                                        opener.clone(),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                        }),
                )
                .into_any_element(),
        )
    }
}
