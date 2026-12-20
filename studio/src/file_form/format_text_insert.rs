//! Studio-only directed authoring for the existing Text Format descriptor.
use crate::catalog::{
    FORMAT_ID,
    action_factory::{ActionPresentation, CatalogAuthoring},
};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Bindings, Input, Variable};

impl ActionPresentation {
    /// Stable Factory rows for initial Text Format only.
    pub(crate) fn format_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version) != (FORMAT_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = crate::catalog::format_v1_fields()?;
        self.ordered_insert_projection(expected)
    }

    /// Author the original exact roles without formatting text or reading Record values.
    pub(crate) fn prepare_format_insert(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [template, values, output] =
            Self::ordered_insert_submission(self.format_insert_fields()?, rows)?;
        self.validate_opaque_text_input(template, &bindings, variables)?;
        let Input::Variable(record) = bindings.inputs.get(values.key)? else {
            return None;
        };
        self.selected_declared_reference(values, variables, record)?;
        let destination = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, destination)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        REGEX_ID,
        action_factory::{ActionIdentity, present},
    };
    use lensweft_editor::{Id, Scalar, Scope};

    #[test]
    fn format_and_regex_reuse_ordered_insert_proof_without_changing_bindings() {
        let v1 = |id| ActionIdentity { id, version: 1 };

        let format = present(v1(FORMAT_ID)).unwrap();
        let regex = present(v1(REGEX_ID)).unwrap();
        let formats = format.format_insert_fields().unwrap();
        let regexes = regex.regex_insert_fields().unwrap();
        let variable = |name, ty, scope| Variable {
            id: Id::new(name).unwrap(),
            name: "Same caption".into(),
            ty,
            scope,
        };
        let vars = [
            variable("format_values", Scalar::Record, Scope::Input),
            variable("format_text", Scalar::Text, Scope::Local),
            variable("regex_matches", Scalar::List, Scope::Output),
        ];
        let format_bindings = Bindings {
            inputs: [
                ("template".into(), Input::Text("  {opaque}  ".into())),
                ("values".into(), Input::Variable(vars[0].id.clone())),
            ]
            .into(),
            outputs: [("text".into(), vars[1].id.clone())].into(),
        };
        let regex_bindings = Bindings {
            inputs: [
                ("text".into(), Input::Text("  original text  ".into())),
                ("pattern".into(), Input::Text("[opaque".into())),
            ]
            .into(),
            outputs: [("matches".into(), vars[2].id.clone())].into(),
        };

        for rows in [regexes, [formats[1], formats[0], formats[2]]] {
            assert!(
                format
                    .prepare_format_insert(rows, format_bindings.clone(), &vars)
                    .is_none()
            );
        }
        for rows in [formats, [regexes[1], regexes[0], regexes[2]]] {
            assert!(
                regex
                    .prepare_regex_insert(rows, regex_bindings.clone(), &vars)
                    .is_none()
            );
        }
        let format_action = format
            .prepare_format_insert(formats, format_bindings.clone(), &vars)
            .unwrap();
        let regex_action = regex
            .prepare_regex_insert(regexes, regex_bindings.clone(), &vars)
            .unwrap();
        for (action, id, bindings) in [
            (format_action, FORMAT_ID, format_bindings),
            (regex_action, REGEX_ID, regex_bindings),
        ] {
            assert_eq!((action.id(), action.version()), (id, 1));
            let Action::Catalog(node) = action else {
                panic!("expected the existing configured action");
            };
            assert_eq!(node.bindings(), &bindings);
        }
    }
}
