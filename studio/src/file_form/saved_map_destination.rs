//! Saved Map Columns v1: one directed DataTable destination, never an Insert entry.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: "data.map_columns",
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

pub(super) const LABEL: Msg = Msg::Source("Table destination", "Bảng đích");

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let presentation = present(ACTION).ok()?;
    let [_, _, field] = presentation.map_columns_insert_fields()?;
    Some((presentation, field))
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

pub(super) fn current(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != (ACTION.id, ACTION.version) {
        return None;
    }
    let (presentation, field) = projection()?;
    let variables = draft.document().variables();
    let selected = node.bindings().outputs.get(field.key)?;
    presentation.selected_writable_destination(field, variables, selected)?;
    // WorkflowDocument guarantees distinct declaration IDs. An unchanged-only
    // form is not a useful offer, and no new destination is created here.
    variables
        .iter()
        .any(|variable| variable.id != *selected && variable.validate_reference(field).is_ok())
        .then_some((&*ENTRY, field))
}
