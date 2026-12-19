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
        let [template, values, output] = self.fields() else {
            return None;
        };
        [template, values, output]
            .into_iter()
            .zip(expected)
            .all(|(row, field)| std::ptr::eq(row.descriptor, field))
            .then_some(expected)
    }

    /// Author the original exact roles without formatting text or reading Record values.
    pub(crate) fn prepare_format_insert(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [template, values, output] = self.format_insert_fields()?;
        if !rows
            .into_iter()
            .zip([template, values, output])
            .all(|(row, canonical)| std::ptr::eq(row, canonical))
        {
            return None;
        }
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
