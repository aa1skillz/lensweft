//! Exact Runtime V1 authoring choices, not execution or a new BindingForm mode.
use super::*;
use lensweft_editor::PriorTextTarget;
pub(super) const RESULT: Msg = Msg::Source("Earlier step result", "Kết quả bước trước");
pub(super) const CHANGED: Msg = Msg::Source(
    "Choose an earlier Text result that is different from the destination.",
    "Chọn kết quả Text của bước trước khác với biến đích.",
);
pub(super) fn action(entry: &Entry) -> bool {
    matches!((entry.id, entry.version), ("text.trim" | "text.replace", 1))
}
pub(super) fn source(entry: &Entry, field: &Field) -> bool {
    action(entry)
        && field.role == FieldRole::Input
        && field.ty == FieldType::Text
        && field.key == "text"
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}
pub(super) fn outputs<'a>(
    draft: &'a Draft,
    target: &Target,
    entry: &Entry,
    field: &Field,
    destination: Option<&Id>,
) -> Result<Vec<&'a Id>, EditError> {
    if !source(entry, field) {
        return Err(EditError::InvalidBinding);
    }
    let mut sources = draft.editor().prior_produced_text_sources(
        PriorTextTarget::Insert(&target.slot),
        entry.id,
        entry.version,
        field,
        destination,
    )?;
    // The first native journey offers only explicitly declared earlier Text outputs.
    sources.retain(|id| {
        draft
            .document()
            .variables()
            .iter()
            .any(|variable| &variable.id == *id && variable.scope == Scope::Output)
    });
    Ok(sources)
}
