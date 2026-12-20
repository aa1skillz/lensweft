//! Exact already-referenced Parse JSON v1 input. Never read the referenced value.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: "data.parse_json",
    version: 1,
};
pub(super) const LABEL: Msg = Msg::Source("Text workflow input", "Đầu vào văn bản của quy trình");

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let (input, _) = portable_json_draft::parse_json_fields()?;
    Some((present(ACTION).ok()?, input))
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    Some(projection()?.1)
}

pub(super) fn candidate<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let (factory, canonical) = projection()?;
    if !std::ptr::eq(field, canonical) {
        return None;
    }
    factory.selected_workflow_input(field, variables, id)
}

pub(super) struct Existing<'a> {
    pub(super) field: &'static Field,
    pub(super) input: &'a Variable,
    pub(super) output: &'a Variable,
}

fn existing(draft: &Draft) -> Option<(ActionPresentation, &'static Field, &Bindings, &Variable)> {
    let node @ Node::Action {
        action: action @ Action::Catalog(step),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != (ACTION.id, ACTION.version) {
        return None;
    }
    let (factory, field) = projection()?;
    let vars = draft.document().variables();
    Some((
        factory,
        field,
        step.bindings(),
        portable_json_draft::saved_destination(node, vars)?,
    ))
}

pub(super) fn current(draft: &Draft) -> Option<Existing<'_>> {
    let (factory, field, bindings, output) = existing(draft)?;
    let input = factory.bound_workflow_input(field, bindings, draft.document().variables())?;
    Some(Existing {
        field,
        input,
        output,
    })
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, Existing<'_>)> {
    let (factory, field, bindings, output) = existing(draft)?;
    let saved = factory.saved_workflow_input(field, bindings, draft.document().variables())?;
    saved.has_alternative.then_some((
        &*ENTRY,
        Existing {
            field,
            input: saved.incumbent,
            output,
        },
    ))
}
