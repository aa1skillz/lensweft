//! Saved Map Columns v1: independent directed Source, Mapping, and destination Single views.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use lensweft_editor::Bindings;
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

    fn projection(self, draft: &Draft) -> Option<(ActionPresentation, &'static Field, &Bindings)> {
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
        Some((presentation, field, bindings))
    }

    pub(super) fn current(self, draft: &Draft) -> Option<(&'static Field, &Variable)> {
        let (presentation, field, bindings) = self.projection(draft)?;
        let current =
            presentation.bound_workflow_input(field, bindings, draft.document().variables())?;
        Some((field, current))
    }

    pub(super) fn editable(self, draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
        let (presentation, field, bindings) = self.projection(draft)?;
        let current =
            presentation.saved_workflow_input(field, bindings, draft.document().variables())?;
        current.has_alternative.then_some((self.entry(), field))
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
    presentation.selected_workflow_input(field, variables, id)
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

/// Fit D32's same-displayed-scope disambiguation to the existing saved Single
/// chooser. Keep its identity, eligibility, order and search roster unchanged.
pub(super) fn disambiguated_output_labels(
    entry: &Entry,
    field: &Field,
    choices: &[(Id, String)],
    variables: &[Variable],
) -> HashMap<Id, String> {
    if field_for_entry(entry).is_none_or(|canonical| !std::ptr::eq(canonical, field)) {
        return HashMap::new();
    }
    // A WorkflowDocument already guarantees each ID is unique. This roster
    // consists only of the prevalidated declarations offered for the row.
    let declared_scopes: HashMap<_, _> = variables
        .iter()
        .filter(|candidate| candidate.validate_reference(field).is_ok())
        .map(|candidate| (&candidate.id, candidate.scope))
        .collect();
    let mut aliases = HashMap::new();
    for scope in [Scope::Local, Scope::Output] {
        let eligible = choices
            .iter()
            .filter(|(id, _)| declared_scopes.get(id) == Some(&scope));
        let mut scoped = eligible.clone().cloned().collect::<Vec<_>>();
        super::ordinary_choice_labels::distinguish(&mut scoped, Id::as_str);
        for ((id, resolved), (_, original)) in scoped.into_iter().zip(eligible) {
            if resolved != *original {
                aliases.insert(id, resolved);
            }
        }
    }
    aliases
}

/// Preserve the exact declaration ID even when a narrow button truncates its
/// caption. The ID is read-only metadata, not a value or permission.
pub(super) fn with_stable_id(caption: String, id: &Id, selector: String) -> Div {
    let parts = id.as_str().as_bytes().chunks(12).map(|part| {
        let text = std::str::from_utf8(part).expect("stable IDs are ASCII");
        div().flex_none().whitespace_nowrap().child(text.to_owned())
    });
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .text_size(px(metrics::CAPTION))
        .line_height(px(15.))
        .child(div().truncate().child(caption))
        .child(
            div()
                .debug_selector(move || selector.clone())
                .flex()
                .flex_wrap()
                .min_w_0()
                .children(parts),
        )
}
