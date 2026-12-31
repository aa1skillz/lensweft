//! Private saved Set Variable v1 out.value; no catalog enrollment.
use super::*;
use crate::catalog::action_factory::FieldIdentity;
use lensweft_editor::{SET_VARIABLE_ID, set_variable_text_fields};
use std::{collections::HashSet, sync::LazyLock};

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: SET_VARIABLE_ID,
    version: 1,
};
const OUTPUT: FieldIdentity<'static> = FieldIdentity {
    action: ACTION,
    role: &FieldRole::Output,
    key: "value",
};
static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));
pub(super) const LABEL: Msg = Msg::Source("Text destination", "Đích Text");
pub(super) const LITERAL_LABEL: Msg = Msg::Source("Text value", "Giá trị Text");
// Keep input and output physically distinct despite both canonical keys being "value".
static LITERAL_ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

pub(super) fn literal_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*LITERAL_ENTRY) {
        return None;
    }
    let [input, _] = set_variable_text_fields()?;
    Some(input)
}

pub(super) fn editable_literal(draft: &Draft) -> Option<(&'static Entry, &'static Field, &str)> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    literal_for_action(action, draft.document().variables())
}

/// Reuse the exact saved literal form projection without changing selection.
/// The catalog Any rows stay physically separate and Text-only.
pub(super) fn literal_for_action<'a>(
    action: &'a Action,
    variables: &[Variable],
) -> Option<(&'static Entry, &'static Field, &'a str)> {
    current_for_action(action, variables)?;
    let Action::Catalog(node) = action else {
        return None;
    };
    let input = literal_for_entry(&LITERAL_ENTRY)?;
    let Input::Text(value) = node.bindings().inputs.get(input.key)? else {
        return None;
    };
    Some((&*LITERAL_ENTRY, input, value))
}

fn factory_output(request: FieldIdentity<'_>) -> Option<&'static Field> {
    if request != OUTPUT {
        return None;
    }
    let [input, output] = set_variable_text_fields()?;
    (input.role == FieldRole::Input
        && input.key == OUTPUT.key
        && output.role == *OUTPUT.role
        && output.key == OUTPUT.key
        && output.ty == FieldType::Any)
        .then_some(output)
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*ENTRY) {
        return None;
    }
    factory_output(OUTPUT)
}

pub(super) fn writable_destination<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    if !std::ptr::eq(field, factory_output(OUTPUT)?) {
        return None;
    }
    let mut exact = variables.iter().filter(|v| &v.id == id);
    let chosen = exact.next()?;
    (exact.next().is_none() && chosen.validate_set_variable_text_destination(field).is_ok())
        .then_some(chosen)
}

pub(super) fn current(draft: &Draft) -> Option<(&'static Field, &Variable)> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    current_for_action(action, draft.document().variables())
}

fn current_for_action<'a>(
    action: &Action,
    variables: &'a [Variable],
) -> Option<(&'static Field, &'a Variable)> {
    let field = factory_output(OUTPUT)?;
    let Action::Catalog(catalog) = action else {
        return None;
    };
    let bindings = catalog.bindings();
    if (action.id(), action.version()) != (ACTION.id, ACTION.version)
        || bindings.inputs.len() != 1
        || !matches!(bindings.inputs.get(OUTPUT.key), Some(Input::Text(_)))
        || bindings.outputs.len() != 1
    {
        return None;
    }
    let chosen = writable_destination(field, variables, bindings.outputs.get(OUTPUT.key)?)?;
    Some((field, chosen))
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let (field, chosen) = current(draft)?;
    draft
        .document()
        .variables()
        .iter()
        .any(|v| {
            v.id != chosen.id
                && v.validate_set_variable_text_destination(field).is_ok()
                && !prior_text_picker::loop_item(draft, &v.id)
        })
        .then_some((&*ENTRY, field))
}

// This is the exact private Factory row, constructed without generic Any admission.
pub(super) fn row(field: &'static Field, draft: &Draft, cx: &mut Context<Studio>) -> Option<Row> {
    let (output, incumbent) = current(draft)?;
    if !std::ptr::eq(field, output) {
        return None;
    }
    let variables = draft.document().variables();
    let mut ids = HashSet::with_capacity(variables.len());
    if !variables.iter().all(|v| ids.insert(&v.id)) {
        return None;
    }
    let choices: Vec<_> = variables
        .iter()
        .filter(|v| v.validate_set_variable_text_destination(field).is_ok())
        .filter(|v| !prior_text_picker::loop_item(draft, &v.id))
        .map(|v| (v.id.clone(), saved_parse_json_destination::caption(v)))
        .collect();
    let index = choices.iter().position(|(id, _)| id == &incumbent.id)? + 1;
    (choices.len() > 1).then(|| Row {
        options: &[],
        read_choice_original: None,
        text_modes: None,
        collision: None,
        field,
        date_destination_scopes: None,
        lookup_destination_scopes: None,
        input: None,
        browser_target: None,
        choices,
        index,
        focus: cx.focus_handle().tab_stop(true),
        new_local: None,
        web_connection: None,
        projection: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_private_text_destination_refuses_same_key_input_forged_field_and_wrong_scope() {
        let [input, output] = set_variable_text_fields().unwrap();
        assert!(std::ptr::eq(factory_output(OUTPUT).unwrap(), output));
        assert!(
            factory_output(FieldIdentity {
                role: &FieldRole::Input,
                ..OUTPUT
            })
            .is_none()
        );
        assert!(
            factory_output(FieldIdentity {
                action: ActionIdentity {
                    version: 2,
                    ..ACTION
                },
                ..OUTPUT
            })
            .is_none()
        );
        let forged = Field {
            role: FieldRole::Output,
            key: "value",
            ty: FieldType::Any,
            required: true,
            choices: lensweft_catalog::Choices::Unspecified,
        };
        let id = Id::new("stable").unwrap();
        let variable = Variable {
            id: id.clone(),
            name: "Same".into(),
            ty: Scalar::Text,
            scope: Scope::Local,
        };
        assert!(writable_destination(input, std::slice::from_ref(&variable), &id).is_none());
        assert!(writable_destination(&forged, std::slice::from_ref(&variable), &id).is_none());
        assert!(writable_destination(output, &[variable.clone(), variable.clone()], &id).is_none());
        for (scope, ty, allowed) in [
            (Scope::Local, Scalar::Text, true),
            (Scope::Output, Scalar::Text, true),
            (Scope::Input, Scalar::Text, false),
            (Scope::Output, Scalar::Json, false),
            (Scope::Local, Scalar::Boolean, false),
        ] {
            let candidate = Variable {
                scope,
                ty,
                ..variable.clone()
            };
            assert_eq!(
                writable_destination(output, &[candidate], &id).is_some(),
                allowed
            );
        }
    }
}
