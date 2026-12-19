//! Saved Text Format v1: the existing Text destination, never a Factory row.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: FORMAT_ID,
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));

pub(super) const LABEL: Msg = Msg::Source("Text destination", "Đích Text");

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let presentation = present(ACTION).ok()?;
    let [_, _, output] = presentation.format_insert_fields()?;
    Some((presentation, output))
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

pub(super) struct Current<'a> {
    pub field: &'static Field,
    pub chosen: &'a Variable,
    pub has_alternative: bool,
}

pub(super) fn current(draft: &Draft) -> Option<Current<'_>> {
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
    let chosen = presentation.selected_writable_destination(field, variables, selected)?;
    let has_alternative = variables
        .iter()
        .any(|variable| &variable.id != selected && variable.validate_reference(field).is_ok());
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
