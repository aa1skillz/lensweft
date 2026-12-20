//! Saved Map Columns v1: independent directed Source, Mapping, and destination Single views.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: "data.map_columns",
    version: 1,
};

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

// Private Single-view identities, never extra Catalog or Factory registrations.
static SOURCE: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));
static MAPPING: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Data, false));

pub(super) const LABEL: Msg = Msg::Source("Table destination", "Bảng đích");

#[derive(Clone, Copy)]
pub(super) enum InputRow {
    Source,
    Mapping,
}

impl InputRow {
    fn entry(self) -> &'static Entry {
        match self {
            Self::Source => &SOURCE,
            Self::Mapping => &MAPPING,
        }
    }

    pub(super) fn for_entry(entry: &Entry) -> Option<Self> {
        [Self::Source, Self::Mapping]
            .into_iter()
            .find(|row| std::ptr::eq(entry, row.entry()))
    }

    fn field(self, [source, mapping, _]: [&'static Field; 3]) -> &'static Field {
        match self {
            Self::Source => source,
            Self::Mapping => mapping,
        }
    }

    pub(super) fn canonical_field(self) -> Option<&'static Field> {
        Some(self.field(present(ACTION).ok()?.map_columns_insert_fields()?))
    }

    pub(super) fn label(self) -> Msg {
        match self {
            Self::Source => Msg::Source("Source table", "Bảng nguồn"),
            Self::Mapping => Msg::Source("Mapping record", "Bản ghi ánh xạ"),
        }
    }

    pub(super) fn editor(self) -> (&'static str, usize) {
        match self {
            Self::Source => ("edit-map-columns-source", 1),
            Self::Mapping => ("edit-map-columns-mapping", 2),
        }
    }

    pub(super) fn disclosure(self) -> &'static str {
        match self {
            Self::Source => "map-saved-source-declaration",
            Self::Mapping => "map-saved-mapping-declaration",
        }
    }

    pub(super) fn chooser(self) -> &'static str {
        match self {
            Self::Source => "map-saved-source-choice",
            Self::Mapping => "map-saved-mapping-choice",
        }
    }

    pub(super) fn scope(self) -> &'static str {
        match self {
            Self::Source => "map-saved-source-scope",
            Self::Mapping => "map-saved-mapping-scope",
        }
    }

    pub(super) fn current(self, draft: &Draft) -> Option<(&'static Field, &Variable)> {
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
        let presentation = present(ACTION).ok()?;
        let fields = presentation.map_columns_insert_fields()?;
        let field = self.field(fields);
        let variables = draft.document().variables();
        let bindings = node.bindings();
        presentation.map_columns_bound_destination(fields, bindings, variables)?;
        let Input::Variable(id) = bindings.inputs.get(field.key)? else {
            return None;
        };
        let current = presentation.selected_declared_reference(field, variables, id)?;
        Some((field, current))
    }

    pub(super) fn editable(self, draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
        let (field, current) = self.current(draft)?;
        let variables = draft.document().variables();
        variables
            .iter()
            .any(|variable| {
                variable.id != current.id
                    && workflow_input(field, variables, &variable.id).is_some()
            })
            .then_some((self.entry(), field))
    }
}

pub(super) fn input_field_for_entry(entry: &Entry) -> Option<&'static Field> {
    InputRow::for_entry(entry)?.canonical_field()
}

pub(super) fn workflow_input<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let presentation = present(ACTION).ok()?;
    let [source, mapping, _] = presentation.map_columns_insert_fields()?;
    if ![source, mapping]
        .into_iter()
        .any(|canonical| std::ptr::eq(canonical, field))
    {
        return None;
    }
    presentation.selected_declared_reference(field, variables, id)
}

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
