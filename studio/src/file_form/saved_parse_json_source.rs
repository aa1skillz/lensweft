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

/// Rebuild the saved reference form of Parse JSON from canonical rows and IDs.
/// This route is only used by saved Edit All. Factory Insert remains literal-only.
pub(super) fn prepare_reference(
    rows: &[&'static Field],
    bindings: &Bindings,
    variables: &[Variable],
) -> Option<Action> {
    let [input, output] = rows else {
        return None;
    };
    let (factory, canonical_input) = projection()?;
    if !std::ptr::eq(*input, canonical_input)
        || input.role != FieldRole::Input
        || input.key != "text"
        || output.role != FieldRole::Output
        || output.key != "value"
    {
        return None;
    }
    let Input::Variable(source_id) = bindings.inputs.get(input.key)? else {
        return None;
    };
    let source = candidate(input, variables, source_id)?;
    let destination_id = bindings.outputs.get(output.key)?;
    let destination = factory.selected_writable_destination(output, variables, destination_id)?;
    let action = Action::catalog(
        ACTION.id,
        ACTION.version,
        Bindings {
            inputs: [(input.key.into(), Input::Variable(source.id.clone()))].into(),
            outputs: [(output.key.into(), destination.id.clone())].into(),
        },
    )
    .ok()?;
    let Action::Catalog(step) = &action else {
        return None;
    };
    (step.bindings().inputs.get(input.key) == Some(&Input::Variable(source.id.clone()))
        && step.bindings().outputs.get(output.key) == Some(&destination.id))
    .then_some(action)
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
