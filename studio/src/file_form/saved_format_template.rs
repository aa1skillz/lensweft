//! Already-authored Text Format v1 Template only. Never resolve variable values.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: FORMAT_ID,
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));

fn projection() -> Option<(ActionPresentation, [&'static Field; 3])> {
    let presentation = present(ACTION).ok()?;
    let fields = presentation.format_insert_fields()?;
    Some((presentation, fields))
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(projection()?.1[0])
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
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
    let (presentation, [template, values, output]) = projection()?;
    let variables = draft.document().variables();
    let bindings = node.bindings();
    presentation.validate_opaque_text_input(template, bindings, variables)?;
    let Input::Variable(record) = bindings.inputs.get(values.key)? else {
        return None;
    };
    presentation.selected_declared_reference(values, variables, record)?;
    presentation.selected_writable_destination(
        output,
        variables,
        bindings.outputs.get(output.key)?,
    )?;
    Some((&*ENTRY, template))
}

pub(super) fn accepts(field: &Field, variables: &[Variable], value: &Input) -> bool {
    let Some((presentation, [template, _, _])) = projection() else {
        return false;
    };
    std::ptr::eq(field, template)
        && match value {
            Input::Text(_) => true,
            Input::Variable(id) => presentation
                .selected_declared_reference(template, variables, id)
                .is_some(),
            _ => false,
        }
}
