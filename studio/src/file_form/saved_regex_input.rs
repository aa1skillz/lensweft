//! Saved Regex v1 input authoring, never evaluation or data inspection.
use super::*;
use crate::catalog::action_factory::ActionPresentation;
use std::sync::LazyLock;

const ACTION: ActionIdentity<'static> = ActionIdentity {
    id: REGEX_ID,
    version: 1,
};

static SOURCE: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));
static PATTERN: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(ACTION.id, Group::Text, false));

#[derive(Clone, Copy)]
pub(super) enum InputRow {
    Source,
    Pattern,
}

fn projection() -> Option<(ActionPresentation, [&'static Field; 3])> {
    let presentation = present(ACTION).ok()?;
    let fields = presentation.regex_insert_fields()?;
    Some((presentation, fields))
}

impl InputRow {
    fn entry(self) -> &'static Entry {
        match self {
            Self::Source => &SOURCE,
            Self::Pattern => &PATTERN,
        }
    }

    pub(super) fn for_entry(entry: &Entry) -> Option<Self> {
        [Self::Source, Self::Pattern]
            .into_iter()
            .find(|row| std::ptr::eq(row.entry(), entry))
    }

    fn field(self, [source, pattern, _]: [&'static Field; 3]) -> &'static Field {
        match self {
            Self::Source => source,
            Self::Pattern => pattern,
        }
    }

    pub(super) fn canonical(self) -> Option<&'static Field> {
        Some(self.field(projection()?.1))
    }

    fn controls(self) -> (&'static str, usize) {
        match self {
            Self::Source => ("edit-regex-source", 0),
            Self::Pattern => ("edit-regex-pattern", 1),
        }
    }

    pub(super) fn accepts(self, field: &Field, variables: &[Variable], value: &Input) -> bool {
        let Some((presentation, fields)) = projection() else {
            return false;
        };
        std::ptr::eq(field, self.field(fields))
            && match value {
                Input::Text(_) => true,
                Input::Variable(id) => presentation
                    .selected_declared_reference(field, variables, id)
                    .is_some(),
                _ => false,
            }
    }

    pub(super) fn editable(self, draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
        Some((self.entry(), self.field(current(draft)?)))
    }
}

pub(super) fn current(draft: &Draft) -> Option<[&'static Field; 3]> {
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
    let (presentation, [source, pattern, output]) = projection()?;
    let vars = draft.document().variables();
    let bindings = node.bindings();
    presentation.validate_opaque_text_input(source, bindings, vars)?;
    presentation.validate_opaque_text_input(pattern, bindings, vars)?;
    presentation.selected_writable_destination(output, vars, bindings.outputs.get(output.key)?)?;
    Some([source, pattern, output])
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    InputRow::for_entry(entry)?.canonical()
}

impl Studio {
    pub(in crate::studio) fn saved_regex_input_properties(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let fields = current(draft)?;
        let mut rows: Vec<_> = [InputRow::Source, InputRow::Pattern]
            .into_iter()
            .map(|row| {
                let (selector, slot) = row.controls();
                SavedField::new(row.field(fields)).open(Some(row.entry()), selector, slot)
            })
            .collect();
        rows.extend(saved_regex_destination::saved_field(draft));
        self.saved_fields(draft, rows, theme, cx)
    }
}
