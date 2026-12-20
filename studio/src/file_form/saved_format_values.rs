//! Exact existing Workflow Input Record for saved Text Format v1. No data reads.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: FORMAT_ID,
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));

pub(super) const LABEL: Msg = Msg::Source("Values record", "Bản ghi giá trị");

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let presentation = present(ACTION).ok()?;
    let [_, values, _] = presentation.format_insert_fields()?;
    if !matches!(
        (&values.role, values.key, &values.ty, values.required),
        (FieldRole::Input, "values", FieldType::Record, true)
    ) || values.choices != lensweft_catalog::Choices::Unspecified
    {
        return None;
    }
    Some((presentation, values))
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(projection()?.1)
}

pub(super) fn workflow_input<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let (presentation, canonical) = projection()?;
    if !std::ptr::eq(field, canonical) {
        return None;
    }
    presentation.selected_declared_reference(field, variables, id)
}

pub(super) struct Current<'a> {
    pub field: &'static Field,
    pub chosen: &'a Variable,
    pub has_alternative: bool,
}

pub(super) fn current(draft: &Draft) -> Option<Current<'_>> {
    // The incumbent Template provider also verifies the exact Format profile,
    // existing Record reference and writable Text result. Reuse that guard.
    saved_format_template::editable(draft)?;
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    let (presentation, field) = projection()?;
    let variables = draft.document().variables();
    let Input::Variable(id) = node.bindings().inputs.get(field.key)? else {
        return None;
    };
    let chosen = presentation.selected_declared_reference(field, variables, id)?;
    let has_alternative = variables
        .iter()
        .any(|variable| variable.id != chosen.id && variable.validate_reference(field).is_ok());
    Some(Current {
        field,
        chosen,
        has_alternative,
    })
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let current = current(draft)?;
    current.has_alternative.then_some((&*ENTRY, current.field))
}
