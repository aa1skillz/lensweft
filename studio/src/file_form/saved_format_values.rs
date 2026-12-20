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
    presentation.selected_workflow_input(field, variables, id)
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
    let saved = presentation.saved_workflow_input(field, node.bindings(), variables)?;
    Some(Current {
        field,
        chosen: saved.incumbent,
        has_alternative: saved.has_alternative,
    })
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let current = current(draft)?;
    current.has_alternative.then_some((&*ENTRY, current.field))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_map_and_format_choice_providers_keep_directed_declared_id_identity() {
        use crate::studio::file_form::saved_map_destination;

        let map = present(ActionIdentity {
            id: "data.map_columns",
            version: 1,
        })
        .unwrap();
        let [source, mapping, output] = map.map_columns_insert_fields().unwrap();
        let (format, values) = projection().unwrap();
        let variable = |name, ty, scope| Variable {
            id: Id::new(name).unwrap(),
            name: "Same caption".into(),
            ty,
            scope,
        };
        let vars = [
            variable("table_source", Scalar::DataTable, Scope::Input),
            variable("record_current", Scalar::Record, Scope::Input),
            variable("record_alternate", Scalar::Record, Scope::Input),
            variable("record_local", Scalar::Record, Scope::Local),
            variable("table_output", Scalar::DataTable, Scope::Output),
        ];

        assert_eq!(source.key, output.key);
        assert!(
            map.selected_declared_reference(output, &vars, &vars[4].id)
                .is_some()
        );
        assert!(
            map.selected_workflow_input(output, &vars, &vars[4].id)
                .is_none()
        );
        assert!(std::ptr::eq(
            saved_map_destination::workflow_input(source, &vars, &vars[0].id).unwrap(),
            &vars[0]
        ));
        for record in [&vars[1], &vars[2]] {
            assert!(std::ptr::eq(
                saved_map_destination::workflow_input(mapping, &vars, &record.id).unwrap(),
                record
            ));
            assert!(std::ptr::eq(
                workflow_input(values, &vars, &record.id).unwrap(),
                record
            ));
        }

        assert!(saved_map_destination::workflow_input(output, &vars, &vars[4].id).is_none());
        assert!(saved_map_destination::workflow_input(source, &vars, &vars[4].id).is_none());
        assert!(saved_map_destination::workflow_input(mapping, &vars, &vars[3].id).is_none());
        assert!(workflow_input(values, &vars, &vars[3].id).is_none());
        assert!(saved_map_destination::workflow_input(values, &vars, &vars[1].id).is_none());
        assert!(workflow_input(mapping, &vars, &vars[1].id).is_none());
        assert!(
            format
                .selected_workflow_input(mapping, &vars, &vars[1].id)
                .is_none()
        );
        assert!(workflow_input(values, &vars, &Id::new("retired").unwrap()).is_none());
    }
}
