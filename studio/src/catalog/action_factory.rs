//! A read-only projection of the existing Studio catalog's authoring surface.
//! Catalog membership is not visibility, binding-form support, or run authority.

use lensweft_catalog::{Availability, Entry as Descriptor, Field, Kind, Role, resolve};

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

    /// Find a row only under its exact action, version, role, and key.
    /// This is not a check of document state or permission to apply a change.
    pub fn field(&self, identity: FieldIdentity<'_>) -> Option<&FieldPresentation> {
        self.fields.iter().find(|field| field.identity == identity)
    }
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
        .and_then(|entry| {
            entry
                .fields()
                .map(|field| {
                    Some(FieldPresentation {
                        identity: FieldIdentity {
                            action: identity,
                            role: &field.role,
                            key: field.key,
                        },
                        descriptor: field,
                        label: binding_label(field)?,
                    })
                })
                .collect::<Option<Vec<_>>>()
        });

    let authoring = if fields.is_some() {
        CatalogAuthoring::BindingForm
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
