//! Existing saved Parse JSON v1 output. Not an Action Factory enrollment.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: "data.parse_json",
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

pub(super) const LABEL: Msg = Msg::Source("JSON destination", "Đích JSON");

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let (_, output) = portable_json_draft::parse_json_fields()?;
    Some((present(ACTION).ok()?, output))
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(projection()?.1)
}

pub(super) fn writable_destination<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let (presentation, canonical) = projection()?;
    if !std::ptr::eq(field, canonical) {
        return None;
    }
    presentation.selected_writable_destination(field, variables, id)
}

pub(super) fn current(draft: &Draft) -> Option<(&'static Field, &Variable)> {
    let (_, field) = projection()?;
    let chosen = portable_json_draft::saved_destination(
        draft.selected_node()?,
        draft.document().variables(),
    )?;
    Some((field, chosen))
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let (field, chosen) = current(draft)?;
    draft
        .document()
        .variables()
        .iter()
        .any(|variable| variable.id != chosen.id && variable.validate_reference(field).is_ok())
        .then_some((&*ENTRY, field))
}

pub(super) fn caption(variable: &Variable) -> String {
    // The final separator is not legal in IDs. Always retaining the exact ID
    // also distinguishes a display name that imitates another choice's caption.
    format!("{} · {}", variable.name, variable.id.as_str())
}
