//! A read-only projection of the existing Studio catalog's authoring surface.
//! Catalog membership is not visibility, binding-form support, or run authority.

use lensweft_catalog::{Availability, Entry as Descriptor, Field, Kind, Role, resolve};

use lensweft_editor::{Action, Bindings, Id, Input, Variable};
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;

use super::{BUSINESS_ID, ENTRIES, ENVIRONMENT_ID, Msg, binding_label};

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
        self.selected_declared_reference(field, variables, selected)
    }

    fn selected_declared_reference<'vars>(
        &self,
        field: &Field,
        variables: &'vars [Variable],
        selected: &Id,
    ) -> Option<&'vars Variable> {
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

    /// Exact ordered existing Date Parse v1 rows; never a saved binding route.
    pub(crate) fn date_parse_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != ("date.parse", 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = super::date_parse_v1_fields()?;
        let [text, format, timezone, output] = self.fields() else {
            return None;
        };
        [text, format, timezone, output]
            .into_iter()
            .zip(expected)
            .all(|(row, field)| std::ptr::eq(row.descriptor, field))
            .then_some(expected)
    }

    /// Prepare only the exact initial Date Parse v1 contract, without evaluating Text.
    pub(crate) fn prepare_date_parse_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let expected = self.date_parse_insert_fields()?;
        if !rows
            .into_iter()
            .zip(expected)
            .all(|(got, field)| std::ptr::eq(got, field))
        {
            return None;
        }
        let [source, format, timezone, output] = expected;
        let validate_input = |field: &Field| match bindings.inputs.get(field.key)? {
            Input::Text(_) => Some(()),
            Input::Variable(id) => self
                .selected_declared_reference(field, variables, id)
                .map(|_| ()),
            _ => None,
        };
        validate_input(source)?;
        validate_input(format)?;
        if bindings.inputs.contains_key(timezone.key) {
            validate_input(timezone)?;
        }
        let selected = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Initial authoring only. Never resolve the authored name or grant system.inspect.
    pub(crate) fn prepare_environment_insertion(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        if self.identity
            != (ActionIdentity {
                id: ENVIRONMENT_ID,
                version: 1,
            })
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let [name, output] = self.fields() else {
            return None;
        };
        if rows
            .iter()
            .zip([name, output])
            .any(|(&row, canonical)| !std::ptr::eq(row, canonical.descriptor))
        {
            return None;
        }
        match bindings.inputs.get(name.identity.key)? {
            Input::Text(_) => (),
            Input::Variable(id) => {
                self.selected_declared_reference(name.descriptor, variables, id)?;
            }
            _ => return None,
        }
        let selected = bindings.outputs.get(output.identity.key)?;
        self.selected_writable_destination(output.descriptor, variables, selected)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    /// Construct an inert v1 draft action from the exact canonical input rows.
    pub(crate) fn prepare_business_insert(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        if (self.identity.id, self.identity.version) != (BUSINESS_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
            || !bindings.outputs.is_empty()
        {
            return None;
        }
        let [code, message] = self.fields() else {
            return None;
        };
        for (row, projected) in rows.into_iter().zip([code, message]) {
            let field = projected.descriptor;
            if !std::ptr::eq(row, field) {
                return None;
            }
            match bindings.inputs.get(field.key) {
                None if !field.required => (),
                Some(Input::Text(text))
                    if text.len() <= MAX_TEXT_BYTES
                        && (!field.required || !text.trim().is_empty()) => {}
                Some(Input::Variable(id)) => {
                    self.selected_declared_reference(field, variables, id)?;
                }
                _ => return None,
            }
        }
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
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

    #[test]
    fn business_authoring_is_exact_input_only_and_round_trips_without_runtime() {
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Scalar, Scope, WorkflowDocument,
            workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, WorkflowDraft, decode},
        };

        let business = v1("queue.raise_business");
        let projection = present(business).unwrap();
        assert_eq!(
            projection.authoring,
            CatalogAuthoring::BindingFormInsertOnly
        );
        assert!(projection.listed_in_studio);
        assert!(
            projection
                .fields()
                .iter()
                .all(|row| *row.identity.role == Role::Input)
        );
        assert_eq!(
            lensweft_catalog::availability(business.id, Some(1)),
            Availability::Unsupported
        );
        let [code, message] = projection.fields() else {
            panic!("canonical Business fields");
        };
        let rows = [code.descriptor, message.descriptor];
        assert_eq!(
            rows.map(|field| (&field.role, field.key, &field.ty, field.required)),
            [
                (&Role::Input, "code", &FieldType::Text, true),
                (&Role::Input, "message", &FieldType::Text, false)
            ]
        );
        let id = |s| Id::new(s).unwrap();
        let variable = |key, ty, scope| Variable {
            id: id(key),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = vec![
            variable("code_input", Scalar::Text, Scope::Input),
            variable("message_input", Scalar::Text, Scope::Input),
            variable("local", Scalar::Text, Scope::Local),
            variable("output", Scalar::Text, Scope::Output),
            variable("wrong", Scalar::Boolean, Scope::Input),
        ];
        let bind = |code, message| {
            let mut bindings = Bindings::default();
            bindings.inputs.insert("code".into(), code);
            if let Some(message) = message {
                bindings.inputs.insert("message".into(), message);
            }
            bindings
        };
        let literal = |value: &str| Input::Text(value.into());
        let reference = |key| Input::Variable(id(key));
        let prepare = |bindings| projection.prepare_business_insert(rows, bindings, &vars);
        for code in [
            literal(""),
            literal("  \t "),
            literal(&"é".repeat(MAX_TEXT_BYTES / 2 + 1)),
            reference("local"),
            reference("output"),
            reference("wrong"),
            reference("absent"),
            Input::Boolean(true),
        ] {
            assert!(prepare(bind(code, None)).is_none());
        }
        assert!(prepare(Bindings::default()).is_none());
        assert!(prepare(bind(literal("c"), Some(reference("local")))).is_none());
        assert!(
            prepare(bind(
                literal("c"),
                Some(literal(&"x".repeat(MAX_TEXT_BYTES + 1)))
            ))
            .is_none()
        );
        assert!(prepare(bind(literal(&"é".repeat(MAX_TEXT_BYTES / 2)), None)).is_some());

        let good = bind(literal("  Đơn 0007  "), Some(literal("")));
        let mut forged = good.clone();
        forged.outputs.insert("code".into(), id("output"));
        assert!(prepare(forged).is_none());
        let mut forged = good.clone();
        forged.inputs.insert("extra".into(), literal("x"));
        assert!(prepare(forged).is_none());
        assert!(
            present(v1("system.log"))
                .unwrap()
                .prepare_business_insert(rows, good.clone(), &vars)
                .is_none()
        );
        assert!(
            present(ActionIdentity {
                id: BUSINESS_ID,
                version: 2
            })
            .is_err()
        );
        assert!(
            projection
                .prepare_business_insert([rows[1], rows[0]], good.clone(), &vars)
                .is_none()
        );
        let copied = Field {
            role: Role::Input,
            key: "code",
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            projection
                .prepare_business_insert([&copied, rows[1]], good.clone(), &vars)
                .is_none()
        );
        let mut ambiguous = vars.clone();
        ambiguous.push(vars[1].clone());
        assert!(
            projection
                .prepare_business_insert(
                    rows,
                    bind(reference("code_input"), Some(reference("message_input"))),
                    &ambiguous,
                )
                .is_none()
        );

        let flow = id("business_authoring_flow");
        let insert = |revision, action| Command::InsertAction {
            slot: InsertionSlot {
                workflow: flow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("business_step"),
            action,
        };
        for bindings in [
            bind(literal("MISSING_ID"), None),
            good,
            bind(reference("code_input"), Some(reference("message_input"))),
            bind(literal("MISSING_ID"), Some(literal("  private fixture  "))),
        ] {
            let action = prepare(bindings.clone()).unwrap();
            let Action::Catalog(step) = &action else {
                panic!("canonical Business action")
            };
            assert_eq!(step.bindings(), &bindings);
            assert!(super::super::binding_entry(&action).is_none());
            let doc =
                WorkflowDocument::with_variables(flow.clone(), 7, vec![], vars.clone()).unwrap();
            let mut draft = WorkflowDraft::new("Synthetic Business", EditorSession::new(doc));
            let before = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(insert(6, action.clone())),
                Err(EditError::StaleRevision {
                    expected: 6,
                    actual: 7
                })
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            draft.dispatch(insert(7, action)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let bytes = draft.to_bytes().unwrap();
            let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                panic!("qualified authored Business draft reopens as editable");
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
            assert_eq!(reopened.editor().document().variables(), vars);
            draft.dispatch(Command::Undo).unwrap();
            assert!(draft.editor().document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), 0);
        }

        // Even the small valid Business fields can overflow an already full
        // draft. Use the same exact compact cap witness as the Map guard.
        let doc = WorkflowDocument::with_variables(flow.clone(), 7, vec![], vars).unwrap();
        let seed = WorkflowDraft::new("n", EditorSession::new(doc))
            .to_bytes()
            .unwrap();
        let mut wire: serde_json::Value = serde_json::from_slice(&seed).unwrap();
        let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
        wire["name"] = serde_json::Value::String("n".repeat(padding + 1));
        let full = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(mut draft) = decode(&full).unwrap() else {
            panic!("existing full draft remains editable");
        };
        assert_eq!(draft.to_bytes().unwrap(), full);
        let action = Action::catalog(business.id, 1, bind(literal("MISSING_ID"), None)).unwrap();
        let original = draft.editor().history_state();
        assert_eq!(
            draft.dispatch(insert(7, action)),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(draft.editor().history_state(), original);
        assert_eq!(draft.to_bytes().unwrap(), full);
    }

    #[test]
    fn environment_factory_saves_only_opaque_declared_text_without_grant() {
        use lensweft_catalog::Effect;
        use lensweft_editor::{
            Command, EditError, EditorSession, InsertionSlot, Scalar, Scope, WorkflowDocument,
            workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, WorkflowDraft, decode},
        };

        let env = present(v1("system.environment")).unwrap();
        let Kind::Action(descriptor) = &env.descriptor.kind else {
            panic!("existing environment descriptor")
        };
        assert_eq!(descriptor.effect, Effect::Read);
        assert_eq!(descriptor.capabilities, ["system.inspect"]);
        assert_eq!(env.authoring, CatalogAuthoring::BindingFormInsertOnly);
        assert_eq!(
            lensweft_catalog::availability(env.identity.id, Some(1)),
            Availability::Unsupported
        );
        let [name, output] = env.fields() else {
            panic!("expected the two directed rows")
        };
        assert_eq!(
            name.identity,
            directed(env.identity.id, &Role::Input, "name")
        );
        assert_eq!(
            output.identity,
            directed(env.identity.id, &Role::Output, "value")
        );
        let rows = [name.descriptor, output.descriptor];

        let id = |s| Id::new(s).unwrap();
        let variable = |key, ty, scope| Variable {
            id: id(key),
            name: "Same".into(),
            ty,
            scope,
        };
        let vars = vec![
            variable("name_a", Scalar::Text, Scope::Input),
            variable("name_b", Scalar::Text, Scope::Input),
            variable("out_a", Scalar::Text, Scope::Local),
            variable("out_b", Scalar::Text, Scope::Output),
            variable("wrong", Scalar::Boolean, Scope::Input),
        ];
        let bind = |input, dest| Bindings {
            inputs: [("name".into(), input)].into(),
            outputs: [("value".into(), id(dest))].into(),
        };
        let literal = Input::Text("  SYNTHETIC_É_0007  ".into());
        let reference = |key| Input::Variable(id(key));
        let good = bind(literal.clone(), "out_a");
        let prepare = |b| env.prepare_environment_insertion(rows, b, &vars);
        for invalid in [
            bind(reference("out_a"), "out_b"),
            bind(reference("wrong"), "out_b"),
            bind(literal.clone(), "name_b"),
            bind(literal.clone(), "absent"),
            bind(Input::Boolean(true), "out_b"),
            Bindings::default(),
        ] {
            assert!(prepare(invalid).is_none());
        }
        assert!(
            env.prepare_environment_insertion([rows[1], rows[0]], good.clone(), &vars)
                .is_none()
        );
        let detached = Field {
            key: rows[0].key,
            role: Role::Input,
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unspecified,
        };
        assert!(
            env.prepare_environment_insertion([&detached, rows[1]], good.clone(), &vars)
                .is_none()
        );
        let foreign = present(v1("text.trim")).unwrap();
        assert!(
            env.prepare_environment_insertion(
                [foreign.fields()[0].descriptor, rows[1]],
                good.clone(),
                &vars
            )
            .is_none()
        );
        for (binding, index) in [(good.clone(), 2), (bind(reference("name_b"), "out_b"), 1)] {
            let mut duplicate = vars.clone();
            duplicate.push(vars[index].clone());
            assert!(
                env.prepare_environment_insertion(rows, binding, &duplicate)
                    .is_none()
            );
        }
        assert!(
            present(ActionIdentity {
                id: env.identity.id,
                version: 2
            })
            .is_err()
        );

        let workflow = id("environment_authoring");
        let insert = |revision, action| Command::InsertAction {
            slot: InsertionSlot {
                workflow: workflow.clone(),
                revision,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("author_step"),
            action,
        };
        for original in [good, bind(reference("name_b"), "out_b")] {
            let action = prepare(original.clone()).unwrap();
            let Action::Catalog(node) = &action else {
                panic!("typed authoring only")
            };
            assert_eq!(node.bindings(), &original);
            assert!(super::super::binding_entry(&action).is_none());
            let doc = WorkflowDocument::with_variables(workflow.clone(), 7, vec![], vars.clone())
                .unwrap();
            let mut draft = WorkflowDraft::new("Authoring only", EditorSession::new(doc));
            let before = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(insert(6, action.clone())),
                Err(EditError::StaleRevision {
                    expected: 6,
                    actual: 7
                })
            );
            let expanded = prepare(bind(
                Input::Text("\"".repeat(MAX_WORKFLOW_BYTES / 2)),
                "out_a",
            ))
            .unwrap();
            assert_eq!(
                draft.dispatch(insert(7, expanded)),
                Err(EditError::InvalidBinding)
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
            draft.dispatch(insert(7, action)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let wire = draft.to_bytes().unwrap();
            let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                panic!("reopen")
            };
            assert_eq!(reopened.to_bytes().unwrap(), wire);
            assert_eq!(reopened.editor().document().variables(), vars);
            let lensweft_editor::Node::Action {
                action: Action::Catalog(saved),
                ..
            } = &reopened.editor().document().body()[0]
            else {
                panic!("canonical directed action");
            };
            assert_eq!(saved.bindings(), &original);
            draft.dispatch(Command::Undo).unwrap();
            assert!(draft.editor().document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }

    #[test]
    fn date_parse_initial_factory_requires_canonical_rows_and_existing_declarations() {
        use lensweft_editor::{Scalar, Scope};
        let f = present(v1("date.parse")).unwrap();
        let rows = super::super::date_parse_v1_fields().unwrap();
        let id = |name| Id::new(name).unwrap();
        let vars = [
            ("first_text", Scope::Input, Scalar::Text),
            ("second_text", Scope::Input, Scalar::Text),
            ("text_local", Scope::Local, Scalar::Text),
            ("date_input", Scope::Input, Scalar::Date),
            ("date_out", Scope::Output, Scalar::Date),
        ]
        .map(|(name, scope, ty)| Variable {
            id: id(name),
            name: "Same".into(),
            scope,
            ty,
        });
        let bindings = |timezone: Option<Input>, destination| {
            let mut inputs = Bindings {
                inputs: [
                    ("text".into(), Input::Variable(id("second_text"))),
                    ("format".into(), Input::Text("  opaque  ".into())),
                ]
                .into(),
                outputs: [("date".into(), id(destination))].into(),
            };
            if let Some(timezone) = timezone {
                inputs.inputs.insert("timezone".into(), timezone);
            }
            inputs
        };
        for timezone in [
            None,
            Some(Input::Text(String::new())),
            Some(Input::Text("  unknown 0007  ".into())),
            Some(Input::Variable(id("first_text"))),
        ] {
            let wire = bindings(timezone, "date_out");
            let actual = f.prepare_date_parse_insertion(rows, wire.clone(), &vars);
            assert_eq!(
                actual,
                Some(Action::catalog("date.parse", 1, wire).unwrap())
            );
        }
        for input in ["text_local", "missing"] {
            let wrong = bindings(Some(Input::Variable(id(input))), "date_out");
            assert!(f.prepare_date_parse_insertion(rows, wrong, &vars).is_none());
        }
        let wrong = bindings(None, "date_input");
        assert!(f.prepare_date_parse_insertion(rows, wrong, &vars).is_none());
        let mut exchanged = rows;
        exchanged.swap(0, 1);
        assert!(
            f.prepare_date_parse_insertion(exchanged, bindings(None, "date_out"), &vars)
                .is_none()
        );
        let valid = Action::catalog("date.parse", 1, bindings(None, "date_out")).unwrap();
        assert!(super::super::binding_entry(&valid).is_none());
    }
}
