//! The fields of a saved step, in contract order under the shared role groups.
//! An Action names only the fields that have an editor of their own; every
//! other field is shown as it is bound, never with its literal.
use super::*;

/// What one Action adds to the shared row of one field.
pub(super) struct SavedField {
    field: &'static Field,
    name: Option<&'static str>,
    value: Option<&'static str>,
    passive: Option<&'static str>,
    open: Option<(&'static Entry, &'static str, usize)>,
    own: Option<AnyElement>,
}

impl SavedField {
    pub(super) fn new(field: &'static Field) -> Self {
        Self {
            field,
            name: None,
            value: None,
            passive: None,
            open: None,
            own: None,
        }
    }

    pub(super) fn name(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }

    /// Said instead of the generic binding summary.
    pub(super) fn value(mut self, value: &'static str) -> Self {
        self.value = Some(value);
        self
    }

    /// Identify the heading, which stays there with or without an editor.
    pub(super) fn passive(mut self, selector: &'static str) -> Self {
        self.passive = Some(selector);
        self
    }

    pub(super) fn open(
        mut self,
        entry: Option<&'static Entry>,
        selector: &'static str,
        slot: usize,
    ) -> Self {
        self.open = entry.map(|entry| (entry, selector, slot));
        self
    }

    /// A whole row the Action already renders itself.
    pub(super) fn own(mut self, row: Option<AnyElement>) -> Self {
        self.own = row;
        self
    }
}

impl Studio {
    /// The library entry of the selected step.
    pub(super) fn selected_entry(&self, draft: &Draft) -> Option<&'static Entry> {
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            return None;
        };
        crate::catalog::registered_entry(action.id(), action.version())
    }

    pub(super) fn saved_fields(
        &self,
        draft: &Draft,
        fields: Vec<SavedField>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let entry = self.selected_entry(draft)?;
        let mut fields = fields;
        let mut panel = div().flex().flex_col().gap_2().min_w_0();
        let mut previous = None;
        for (index, field) in entry.fields().enumerate() {
            let group = properties_sections::Kind::from_role(&field.role);
            if previous != Some(group) {
                panel = panel.child(properties_sections::heading(
                    index,
                    group,
                    self.locale,
                    theme,
                ));
                previous = Some(group);
            }
            let row = fields
                .iter()
                // One key can name both an input and an output.
                .position(|own| own.field.role == field.role && own.field.key == field.key)
                .map_or_else(|| SavedField::new(field), |at| fields.swap_remove(at));
            panel = panel.child(self.saved_field_row(draft, entry, index, row, theme, cx)?);
        }
        Some(panel.into_any_element())
    }

    /// What a step holds when nothing here can edit it. Steps with controls of
    /// their own above the panel are not repeated.
    pub(crate) fn read_only_step_fields(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.has_controls_above(draft) || saved_request_input::current(draft).is_some() {
            return None;
        }
        self.saved_fields(draft, Vec::new(), theme, cx)
    }

    /// Parse JSON, Extract JSON and Set variable keep a source or destination
    /// control above the field list.
    pub(super) fn has_controls_above(&self, draft: &Draft) -> bool {
        draft.selected_node().is_some_and(|node| {
            crate::studio::typed_json_binding::selected(node, draft.document().variables())
                .is_some()
        }) || saved_parse_json_destination::current(draft).is_some()
            || saved_set_variable_destination::current(draft).is_some()
    }

    /// One heading, the bound value and where it comes from.
    pub(super) fn saved_field_row(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        index: usize,
        row: SavedField,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let SavedField {
            field,
            name,
            value,
            passive,
            open,
            own,
        } = row;
        if own.is_some() {
            return own;
        }
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            return None;
        };
        let locale = self.locale;
        let variables = draft.document().variables();
        let names = name_counts(variables);
        let labelled = open.map_or(entry, |(own, ..)| own);
        let name = name.unwrap_or_else(|| form_label(labelled, field, locale));
        // The exact declaration, since two variables can share a name.
        let declared = match field.role {
            FieldRole::Output => node.bindings().outputs.get(field.key),
            _ => match node.bindings().inputs.get(field.key) {
                Some(Input::Variable(id)) => Some(id),
                _ => None,
            },
        }
        .and_then(|id| variables.iter().find(|variable| variable.id == *id));
        let prior_path = declared
            .filter(|_| prior_text_picker::excel_read_path(entry, field))
            .and_then(|variable| {
                prior_text_picker::saved_source(draft, entry, field, variable, locale)
                    .map(|source| (variable, source))
            });
        let (value, scope) = if let Some((variable, source)) = &prior_path {
            (variable_label(variable, &names), Some(source.clone()))
        } else {
            let (bound, scope) =
                saved_all::summary(entry, field, node.bindings(), variables, &names, locale);
            (value.map_or(bound, str::to_owned), scope)
        };
        let declared = declared.filter(|_| scope.is_some());
        let caption = match (prior_path, declared) {
            (Some((_, source)), _) => binding_choice_label(name, &value, Some(&source)),
            (None, Some(variable)) => binding_choice_label(
                name,
                &saved_parse_json_destination::caption(variable),
                binding_relationship(variable, field, locale),
            ),
            (None, None) => binding_choice_label(name, &value, None),
        };
        let heading = field_anatomy::property_heading(
            index,
            field,
            name,
            false,
            locale,
            theme,
            ElementId::Name(
                format!(
                    "saved-field-heading-{}-{index}-{:p}-{}-{}-{}-{}",
                    open.map_or(entry.id, |(_, selector, _)| selector),
                    Rc::as_ptr(&self.document_session),
                    draft.document().revision(),
                    draft.selected.as_ref().map_or("", Id::as_str),
                    locale.name(),
                    theme.panel
                )
                .into(),
            ),
            !self.blocked(cx),
        );
        let heading = match passive {
            Some(selector) => div()
                .id(selector)
                .debug_selector(move || selector.into())
                .role(Role::Label)
                .aria_label(caption.clone())
                .min_w_0()
                .child(heading)
                .into_any_element(),
            None => heading.into_any_element(),
        };
        let shown = field_anatomy::held(
            if scope.is_some() {
                field_anatomy::unwrap_binding_caption(&value).to_owned()
            } else {
                value.clone()
            },
            declared.map(|variable| variable.ty),
            theme,
        )
        .into_any_element();
        let inline = open.and_then(|(_, _, slot)| self.inline_editor(slot, name, theme, cx));
        let control = match open {
            Some(_) if inline.is_some() => inline?,
            Some((route, selector, slot)) => self
                .pinned_saved_field_control(draft, (route, field), selector, slot, theme, cx)?
                .when(!self.blocked(cx), |control| {
                    control.when_some(scope.as_deref(), |control, scope| {
                        control.tooltip(commands::tip(theme, &format!("{value} · {scope}")))
                    })
                })
                .aria_description(match &scope {
                    Some(scope) => format!("{value} · {scope}"),
                    None => value,
                })
                .child(shown)
                .child(field_anatomy::value_mark(
                    scope.is_some() || field.role == FieldRole::Output,
                    theme,
                ))
                .into_any_element(),
            None => div()
                .id((
                    "saved-field-value",
                    index
                        + if field.role == FieldRole::Output {
                            100
                        } else {
                            0
                        },
                ))
                .role(Role::Label)
                .aria_label(caption)
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .min_h(px(metrics::BUTTON))
                .px_2()
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .child(shown)
                .into_any_element(),
        };
        Some(
            field_anatomy::row()
                .w_full()
                .child(heading)
                .child(control)
                .into_any_element(),
        )
    }

    /// A single field with its own editor, outside a whole field list.
    pub(super) fn pinned_saved_field_button(
        &self,
        draft: &Draft,
        (entry, field): (&'static Entry, &'static Field),
        selector: &'static str,
        slot: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let row = SavedField::new(field).open(Some(entry), selector, slot);
        self.saved_field_row(draft, entry, slot, row, theme, cx)
    }
}
