//! Exact saved Request Input v2 Single projections. Never run a prompt or expand modes.
use super::*;

fn request_input_saved_entry() -> Option<&'static Entry> {
    crate::catalog::registered_entry(
        crate::catalog::SYSTEM_REQUEST_INPUT_ID,
        crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
    )
    .filter(|entry| entry.request_input_insert())
}

pub(super) fn owns_field(entry: &Entry, field: &Field) -> bool {
    request_input_saved_entry().is_some_and(|exact| std::ptr::eq(exact, entry))
        && crate::catalog::request_input_v2_fields()
            .is_some_and(|fields| fields.into_iter().any(|exact| std::ptr::eq(exact, field)))
}

pub(super) fn selected_field(entry: &Entry, mode: FormMode) -> Option<&'static Field> {
    let FormMode::Single(field) = mode else {
        return None;
    };
    owns_field(entry, field).then_some(field)
}

pub(super) fn current(draft: &Draft) -> Option<(&'static Entry, &Variable)> {
    let entry = request_input_saved_entry()?;
    let [schema, timeout, values] = crate::catalog::request_input_v2_fields()?;
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != (entry.id, entry.version) {
        return None;
    }
    let bindings = node.bindings();
    if bindings.inputs.len() != 2
        || bindings.outputs.len() != 1
        || !matches!(bindings.inputs.get(schema.key), Some(Input::Json(value))
            if lensweft_editor::request_input_schema_valid(value))
        || !matches!(bindings.inputs.get(timeout.key), Some(Input::Duration(duration)) if duration.request_input_timeout().is_some())
    {
        return None;
    }
    let destination = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    })
    .ok()?
    .selected_writable_destination(
        values,
        draft.document().variables(),
        bindings.outputs.get(values.key)?,
    )?;
    Some((entry, destination))
}

pub(super) fn editable(draft: &Draft, entry: &Entry, field: &Field) -> bool {
    let Some((exact, incumbent)) = current(draft) else {
        return false;
    };
    if !std::ptr::eq(exact, entry) || !owns_field(entry, field) {
        return false;
    }
    if field.role == FieldRole::Input {
        return true;
    }
    let variables = draft.document().variables();
    let Ok(factory) = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    }) else {
        return false;
    };
    variables.iter().any(|variable| {
        variable.id != incumbent.id
            && factory
                .selected_writable_destination(field, variables, &variable.id)
                .is_some()
    })
}

// The current Insert editor is kept intact. Seed only an exact saved
// literal through the existing input, never from a variable or raw response.
pub(super) fn seed_literal(
    editor: &LiteralEditor,
    field: &Field,
    prior: Option<&Input>,
    window: &mut Window,
    cx: &mut Context<Studio>,
) -> Option<()> {
    use gpui::EntityInputHandler;
    let [schema, timeout, _] = crate::catalog::request_input_v2_fields()?;
    let text = match prior? {
        Input::Json(value) if std::ptr::eq(field, schema) => value.as_value().to_string(),
        Input::Duration(value) if std::ptr::eq(field, timeout) => {
            value.request_input_timeout()?.millis().to_string()
        }
        _ => return None,
    };
    editor.entity().update(cx, |input, c| {
        input.replace_text_in_range(Some(0..0), &text, window, c);
    });
    Some(())
}

pub(super) fn properties(
    studio: &Studio,
    draft: &Draft,
    theme: Theme,
    cx: &Context<Studio>,
) -> Option<AnyElement> {
    let (entry, destination) = current(draft)?;
    let [schema, timeout, values] = crate::catalog::request_input_v2_fields()?;
    let caption = binding_choice_label(
        form_label(entry, values, studio.locale),
        &saved_parse_json_destination::caption(destination),
        binding_relationship(destination, values, studio.locale),
    );
    let buttons = [
        (schema, "request-input-v2-edit-schema"),
        (timeout, "request-input-v2-edit-timeout"),
        (values, "request-input-v2-edit-values"),
    ]
    .into_iter()
    .enumerate()
    .filter_map(|(slot, (field, selector))| {
        editable(draft, entry, field)
            .then(|| {
                studio.pinned_saved_field_button(draft, (entry, field), selector, slot, theme, cx)
            })
            .flatten()
    });
    Some(
        div()
            .id("request-input-saved")
            .debug_selector(|| "request-input-v2-saved-properties".into())
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_size(px(metrics::CAPTION))
                    .child(studio.locale.label(REQUEST_INPUT_NO_EXECUTION)),
            )
            .child(
                div()
                    .id("request-input-values-caption")
                    .debug_selector(|| "request-input-v2-saved-values-caption".into())
                    .role(Role::Label)
                    .aria_label(caption.clone())
                    .child(caption),
            )
            .child(div().flex().flex_wrap().gap_1().children(buttons))
            .into_any_element(),
    )
}
