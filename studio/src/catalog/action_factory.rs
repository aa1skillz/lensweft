//! A read-only projection of the existing Studio catalog's authoring surface.
//! Catalog membership is not visibility, binding-form support, or run authority.

use lensweft_catalog::{Availability, Entry as Descriptor, Field, Kind, Role, resolve};

use lensweft_editor::{Id, Variable};

use super::{ENTRIES, Msg, binding_label};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ActionIdentity<'a> {
    pub id: &'a str,
    pub version: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FieldIdentity<'a> {
    pub action: ActionIdentity<'a>,
    pub role: &'a Role,
    pub key: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CatalogAuthoring {
    /// The existing Studio catalog does not offer insertion for this action.
    NotOffered,
    /// The existing Studio catalog offers insertion outside the binding form.
    Dedicated,
    BindingForm,
    /// Explicit initial insertion only; existing nodes have their own Properties.
    BindingFormInsertOnly,
}

pub(crate) struct FieldPresentation {
    pub identity: FieldIdentity<'static>,
    pub descriptor: &'static Field,
    pub label: Msg,
}

pub(crate) struct ActionPresentation {
    pub identity: ActionIdentity<'static>,
    pub descriptor: &'static Descriptor,
    /// An entry exists in Studio's list, not necessarily in a particular query's results.
    pub listed_in_studio: bool,
    pub authoring: CatalogAuthoring,
    fields: Vec<FieldPresentation>,
}

impl ActionPresentation {
    /// Existing form rows only, in original descriptor order. Never adds a binding mode.
    pub fn fields(&self) -> &[FieldPresentation] {
        &self.fields
    }

    /// Find a unique row only under its exact action, version, role, and key.
    /// This is not a check of document state or permission to apply a change.
    pub fn field(&self, identity: FieldIdentity<'_>) -> Option<&FieldPresentation> {
        let mut matches = self
            .fields
            .iter()
            .filter(|field| field.identity == identity);
        let unique = matches.next()?;
        matches.next().is_none().then_some(unique)
    }
    /// Project the selected declaration for this existing canonical output.
    /// Display only: this does not authorize or apply a document change.
    pub(crate) fn selected_writable_destination<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
        if field.role != Role::Output {
            return None;
        }
        let row = self.field(FieldIdentity {
            action: self.identity,
            role: &field.role,
            key: field.key,
        })?;
        if !std::ptr::eq(row.descriptor, field) {
            return None;
        }
        let mut exact = variables.iter().filter(|variable| &variable.id == selected);
        let only = exact.next()?;
        if exact.next().is_some() {
            return None;
        }
        only.validate_reference(row.descriptor).ok()?;
        Some(only)
    }
}

// Preserve the existing projected rows and their order, but do not give
// Insert/Edit All an ambiguous list when Single would refuse the same identity.
fn project_form_fields(
    action: ActionIdentity<'static>,
    descriptors: impl Iterator<Item = &'static Field>,
) -> Option<Vec<FieldPresentation>> {
    let mut fields = Vec::<FieldPresentation>::new();
    for descriptor in descriptors {
        let identity = FieldIdentity {
            action,
            role: &descriptor.role,
            key: descriptor.key,
        };
        if fields.iter().any(|field| field.identity == identity) {
            return None;
        }
        fields.push(FieldPresentation {
            identity,
            descriptor,
            label: binding_label(descriptor)?,
        });
    }
    Some(fields)
}

pub(crate) fn present(identity: ActionIdentity<'_>) -> Result<ActionPresentation, Availability> {
    let descriptor = resolve(identity.id, Some(identity.version))?;
    let Kind::Action(action) = &descriptor.kind else {
        return Err(Availability::Structural);
    };
    let identity = ActionIdentity {
        id: descriptor.id,
        version: action.version,
    };
    let listed = ENTRIES
        .iter()
        .find(|entry| (entry.id, entry.version) == (identity.id, identity.version));

    let fields = listed
        .filter(|entry| entry.uses_binding_form())
        .and_then(|entry| project_form_fields(identity, entry.fields()));

    let authoring = if fields.is_some() {
        if listed.is_some_and(|entry| entry.factory_insert_only()) {
            CatalogAuthoring::BindingFormInsertOnly
        } else {
            CatalogAuthoring::BindingForm
        }
    } else if listed.is_some_and(|entry| !entry.uses_binding_form() && entry.can_insert()) {
        CatalogAuthoring::Dedicated
    } else {
        CatalogAuthoring::NotOffered
    };
    Ok(ActionPresentation {
        identity,
        descriptor,
        listed_in_studio: listed.is_some(),
        authoring,
        fields: fields.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::Locale;
    use super::*;
    use lensweft_catalog::{Choices, FieldType};

    fn v1(id: &str) -> ActionIdentity<'_> {
        ActionIdentity { id, version: 1 }
    }

    fn directed<'a>(id: &'a str, role: &'a Role, key: &'a str) -> FieldIdentity<'a> {
        FieldIdentity {
            action: v1(id),
            role,
            key,
        }
    }

    #[test]
    fn exact_resolution_never_falls_back() {
        assert!(matches!(
            present(ActionIdentity {
                id: "text.trim",
                version: 2,
            }),
            Err(Availability::UnknownVersion)
        ));
        assert!(matches!(
            present(v1("control.if")),
            Err(Availability::UnknownVersion)
        ));
        assert!(matches!(
            present(v1("Trim text")),
            Err(Availability::UnknownId)
        ));
    }

    #[test]
    fn membership_listing_and_existing_authoring_are_distinct() {
        let hidden = present(v1("var.set")).unwrap();
        assert!(!hidden.listed_in_studio);
        assert_eq!(hidden.authoring, CatalogAuthoring::NotOffered);
        assert!(hidden.fields().is_empty());

        let view_only = present(v1("browser.wait")).unwrap();
        assert!(view_only.listed_in_studio);
        assert_eq!(view_only.authoring, CatalogAuthoring::NotOffered);
        assert!(view_only.fields().is_empty());

        let log = present(v1("system.log")).unwrap();
        assert!(log.listed_in_studio);
        assert_eq!(log.authoring, CatalogAuthoring::Dedicated);
        assert!(log.fields().is_empty());
    }

    #[test]
    fn same_key_is_directed_and_localized_from_existing_labels() {
        let replace = present(v1("text.replace")).unwrap();
        assert_eq!(replace.identity, v1("text.replace"));
        assert_eq!(replace.authoring, CatalogAuthoring::BindingForm);
        let input = replace
            .field(directed("text.replace", &Role::Input, "text"))
            .unwrap();
        let output = replace
            .field(directed("text.replace", &Role::Output, "text"))
            .unwrap();
        assert_ne!(input.identity, output.identity);
        for locale in [Locale::En, Locale::Vi] {
            assert_ne!(locale.label(input.label), locale.label(output.label));
            assert!(!locale.label(input.label).trim().is_empty());
            assert!(!locale.label(output.label).trim().is_empty());
        }
        let Kind::Action(action) = &replace.descriptor.kind else {
            panic!("expected exact action")
        };
        assert!(
            action
                .fields
                .iter()
                .any(|f| std::ptr::eq(f, input.descriptor))
        );
        assert!(
            action
                .fields
                .iter()
                .any(|f| std::ptr::eq(f, output.descriptor))
        );
    }

    #[test]
    fn rejects_duplicate_exact_identity_but_keeps_the_opposite_role() {
        let mut replace = present(v1("text.replace")).unwrap();
        let input = directed("text.replace", &Role::Input, "text");
        let output = directed("text.replace", &Role::Output, "text");
        let original_order: Vec<_> = replace.fields().iter().map(|row| row.identity).collect();

        for (duplicate, other) in [(input, output), (output, input)] {
            let row = replace.field(duplicate).unwrap();
            let repeated = FieldPresentation {
                identity: row.identity,
                descriptor: row.descriptor,
                label: row.label,
            };
            let original = repeated.descriptor;
            let opposite = replace.field(other).unwrap().descriptor;
            replace.fields.push(repeated);
            assert!(replace.field(duplicate).is_none());
            assert!(std::ptr::eq(
                replace.field(other).unwrap().descriptor,
                opposite
            ));
            replace.fields.pop().unwrap();
            assert!(std::ptr::eq(
                replace.field(duplicate).unwrap().descriptor,
                original
            ));
        }
        assert!(
            replace
                .fields()
                .iter()
                .map(|row| row.identity)
                .eq(original_order)
        );
    }

    #[test]
    fn rejects_duplicate_bulk_rows_without_collapsing_opposite_roles_or_order() {
        let replace = present(v1("text.replace")).unwrap();
        let input = directed("text.replace", &Role::Input, "text");
        let output = directed("text.replace", &Role::Output, "text");
        assert_ne!(input, output);
        let canonical = replace.fields().iter().map(|row| row.descriptor);
        let projected = project_form_fields(replace.identity, canonical.clone()).unwrap();
        assert_eq!(projected.len(), replace.fields().len());
        for (actual, expected) in projected.iter().zip(replace.fields()) {
            assert_eq!(actual.identity, expected.identity);
            assert!(std::ptr::eq(actual.descriptor, expected.descriptor));
        }
        assert_eq!(projected.first().unwrap().identity, input);
        assert_eq!(projected.last().unwrap().identity, output);

        for duplicate in [
            replace.field(input).unwrap(),
            replace.field(output).unwrap(),
        ] {
            assert!(
                project_form_fields(
                    replace.identity,
                    canonical
                        .clone()
                        .chain(std::iter::once(duplicate.descriptor)),
                )
                .is_none(),
                "a repeated directed identity cannot reach bulk authoring"
            );
        }

        let split = present(v1("text.split")).unwrap();
        assert_eq!(split.authoring, CatalogAuthoring::BindingForm);
        let parts = split.fields().last().unwrap();
        assert_eq!(
            parts.identity,
            directed("text.split", &Role::Output, "parts")
        );
        assert_eq!(parts.descriptor.ty, FieldType::List);
        assert!(std::ptr::eq(
            parts.descriptor,
            split.field(parts.identity).unwrap().descriptor
        ));
    }

    #[test]
    fn rejects_stale_action_version_role_or_key() {
        let replace = present(v1("text.replace")).unwrap();
        assert!(
            replace
                .field(directed("text.trim", &Role::Input, "text"))
                .is_none()
        );
        let mut stale = directed("text.replace", &Role::Input, "text");
        stale.action.version = 2;
        assert!(replace.field(stale).is_none());
        assert!(
            replace
                .field(directed("text.replace", &Role::Output, "from"))
                .is_none()
        );
        assert!(
            replace
                .field(directed("text.replace", &Role::Input, "renamed"))
                .is_none()
        );
    }

    #[test]
    fn projects_only_the_exact_writable_split_destination() {
        use lensweft_editor::{Scalar, Scope};
        let split = present(v1("text.split")).unwrap();
        let parts = split
            .field(directed("text.split", &Role::Output, "parts"))
            .unwrap()
            .descriptor;
        let input = split
            .field(directed("text.split", &Role::Input, "text"))
            .unwrap()
            .descriptor;
        let declaration = |id, ty, scope| Variable {
            id: Id::new(id).unwrap(),
            name: "Same name".into(),
            ty,
            scope,
        };
        let variables = [
            declaration("local_parts", Scalar::List, Scope::Local),
            declaration("output_parts", Scalar::List, Scope::Output),
            // Pure contract decoy: List/Input cannot be installed in a Studio document.
            declaration("input_parts", Scalar::List, Scope::Input),
            declaration("wrong_type", Scalar::Text, Scope::Output),
        ];
        let select = |field, id| split.selected_writable_destination(field, &variables, id);
        for (index, scope) in [(0, Scope::Local), (1, Scope::Output)] {
            let declaration = &variables[index];
            let result = select(parts, &declaration.id).unwrap();
            assert!(std::ptr::eq(result, declaration));
            assert_eq!(result.scope, scope);
        }
        for invalid in &variables[2..] {
            assert!(select(parts, &invalid.id).is_none());
        }
        let removed = Id::new("removed").unwrap();
        assert!(select(parts, &removed).is_none());
        assert!(select(input, &variables[0].id).is_none());
        let detached = Field {
            role: Role::Output,
            key: "parts",
            ty: FieldType::List,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(select(&detached, &variables[0].id).is_none());
        let duplicate = [
            variables[0].clone(),
            declaration("local_parts", Scalar::Text, Scope::Input),
        ];
        assert!(
            split
                .selected_writable_destination(parts, &duplicate, &variables[0].id)
                .is_none()
        );
    }

    #[test]
    fn date_choices_and_lookup_types_remain_canonical() {
        let date = present(v1("date.boundary")).unwrap();
        let which = date
            .field(directed("date.boundary", &Role::Input, "which"))
            .unwrap();
        assert_eq!(
            which.descriptor.choices,
            Choices::Known(&["start_of_month", "end_of_month"])
        );
        let lookup = present(v1("data.lookup")).unwrap();
        assert_eq!(lookup.authoring, CatalogAuthoring::BindingForm);
        let shapes: Vec<_> = lookup
            .fields()
            .iter()
            .map(|field| {
                (
                    field.identity.role,
                    field.identity.key,
                    &field.descriptor.ty,
                )
            })
            .collect();
        assert_eq!(
            shapes,
            [
                (&Role::Input, "table", &FieldType::DataTable),
                (&Role::Input, "key", &FieldType::Record),
                (&Role::Output, "record", &FieldType::Record),
            ]
        );
        assert_eq!(
            lensweft_catalog::availability("data.lookup", Some(1)),
            Availability::Unsupported
        );
    }

    #[test]
    fn parse_json_initial_offer_is_separate_from_ordinary_factory_forms() {
        let parse = present(v1("data.parse_json")).unwrap();
        assert!(parse.listed_in_studio);
        assert_eq!(parse.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert!(matches!(
            parse.fields(),
            [input, output]
                if input.identity == directed("data.parse_json", &Role::Input, "text")
                    && input.descriptor.ty == FieldType::Text
                    && output.identity == directed("data.parse_json", &Role::Output, "value")
                    && output.descriptor.ty == FieldType::JSON
        ));
        assert!(
            parse
                .field(directed("data.extract_json", &Role::Output, "value"))
                .is_none()
        );
        let extract = present(v1("data.extract_json")).unwrap();
        assert!(!extract.listed_in_studio);
        assert_eq!(extract.authoring, CatalogAuthoring::NotOffered);
        assert!(extract.fields().is_empty());
    }

    #[test]
    fn existing_hidden_optional_fields_are_not_revealed() {
        let csv = present(v1("csv.read")).unwrap();
        assert_eq!(csv.authoring, CatalogAuthoring::BindingForm);
        let Kind::Action(action) = &csv.descriptor.kind else {
            panic!("expected exact action")
        };
        assert!(action.fields.iter().any(|field| field.key == "schema"));
        assert!(
            csv.field(directed("csv.read", &Role::Input, "schema"))
                .is_none()
        );
    }
}
