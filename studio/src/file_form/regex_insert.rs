//! Studio-only directed initial Regex authoring; no regex evaluation.
use crate::catalog::{
    REGEX_ID,
    action_factory::{ActionPresentation, CatalogAuthoring},
};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Bindings, Variable};

impl ActionPresentation {
    pub(crate) fn regex_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version) != (REGEX_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        let expected = crate::catalog::regex_v1_fields()?;
        let [source, pattern, output] = self.fields() else {
            return None;
        };
        [source, pattern, output]
            .into_iter()
            .zip(expected)
            .all(|(row, field)| std::ptr::eq(row.descriptor, field))
            .then_some(expected)
    }

    pub(crate) fn prepare_regex_insert(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [source, pattern, output] = self.regex_insert_fields()?;
        if !rows
            .into_iter()
            .zip([source, pattern, output])
            .all(|(row, canonical)| std::ptr::eq(row, canonical))
        {
            return None;
        }
        self.validate_opaque_text_input(source, &bindings, variables)?;
        self.validate_opaque_text_input(pattern, &bindings, variables)?;
        let destination = bindings.outputs.get(output.key)?;
        self.selected_writable_destination(output, variables, destination)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }
}
