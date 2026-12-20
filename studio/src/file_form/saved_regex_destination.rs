//! Existing saved Regex v1 List destination. No evaluation or value reads.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: REGEX_ID,
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));

fn projection() -> Option<(ActionPresentation, &'static Field)> {
    let presentation = present(ACTION).ok()?;
    let [_, _, matches] = presentation.regex_insert_fields()?;
    Some((presentation, matches))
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

struct Current<'a> {
    field: &'static Field,
    chosen: &'a Variable,
    has_alternative: bool,
}

fn current(draft: &Draft) -> Option<Current<'_>> {
    let [_, _, field] = saved_regex_input::current(draft)?;
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    let (presentation, canonical) = projection()?;
    if !std::ptr::eq(field, canonical) {
        return None;
    }
    let variables = draft.document().variables();
    let selected = node.bindings().outputs.get(field.key)?;
    let chosen = presentation.selected_writable_destination(field, variables, selected)?;
    let has_alternative = variables.iter().any(|variable| {
        variable.id != chosen.id
            && presentation
                .selected_writable_destination(field, variables, &variable.id)
                .is_some()
    });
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

impl Studio {
    pub(super) fn saved_regex_destination_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let current = current(draft)?;
        let caption = binding_choice_label(
            label(current.field, self.locale),
            &saved_parse_json_destination::caption(current.chosen),
            binding_relationship(current.chosen, current.field, self.locale),
        );
        let opener = if current.has_alternative {
            self.pinned_saved_field_button(
                draft,
                (&*ENTRY, current.field),
                "edit-regex-matches-destination",
                2,
                theme,
                cx,
            )
        } else {
            None
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .id("saved-regex-matches-caption")
                        .role(Role::Label)
                        .when(!current.has_alternative, |d| {
                            d.debug_selector(|| "saved-regex-matches-passive".into())
                        })
                        .child(caption),
                )
                .children(opener)
                .into_any_element(),
        )
    }
}
