//! Saved Extract JSON v1 output only; never registered in the Studio catalog.
use super::*;
use std::sync::LazyLock;

const ACTION: &str = "data.extract_json";
static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION, Group::Data, false));

pub(super) fn field() -> Option<&'static Field> {
    let canonical = lensweft_catalog::resolve(ACTION, Some(1)).ok()?;
    let lensweft_catalog::Kind::Action(action) = &canonical.kind else {
        return None;
    };
    let mut outputs = action
        .fields
        .iter()
        .filter(|field| field.role == FieldRole::Output);
    let field = outputs.next()?;
    (outputs.next().is_none()
        && field.key == "value"
        && field.ty == FieldType::JSON
        && field.required
        && field.choices == lensweft_catalog::Choices::Unspecified)
        .then_some(field)
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    field()
}

pub(super) fn current(draft: &Draft) -> Option<(&'static Field, &Variable)> {
    let field = field()?;
    let vars = draft.document().variables();
    let selected = typed_json_binding::selected(draft.selected_node()?, vars)?;
    let chosen = vars
        .iter()
        .find(|v| &v.id == selected.output && v.validate_reference(field).is_ok())?;
    Some((field, chosen))
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let (field, chosen) = current(draft)?;
    draft
        .document()
        .variables()
        .iter()
        .any(|var| var.id != chosen.id && var.validate_reference(field).is_ok())
        .then_some((&*ENTRY, field))
}
