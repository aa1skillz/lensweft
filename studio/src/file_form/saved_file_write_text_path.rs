//! Already-authored File Write Text v1 target Path only. Never open or write it.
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

struct Current<'a> {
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
    node.bindings().inputs.get(path.key)?;
    let destination = exact_declaration(
        output,
        draft.document().variables(),
        node.bindings().outputs.get(output.key)?,
    )?;
    Some(Current {
        path,
        output,
        destination,
    })
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    Some((&*ENTRY, current(draft)?.path))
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
        let destination_label = self.locale.label(Msg::Source(
            "Result FilePath variable",
            "Biến FilePath kết quả",
        ));
        let caption = binding_choice_label(
            destination_label,
            &variable_label(saved.destination, &names),
            binding_relationship(saved.destination, saved.output, self.locale),
        );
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
                .child(Self::property_value(
                    self.locale.label(Msg::Source(
                        "Collision policy · Fail if destination exists",
                        "Chính sách xung đột · Báo lỗi nếu đích đã tồn tại",
                    )),
                    theme,
                ))
                .into_any_element(),
        )
    }
}
