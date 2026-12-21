//! Validate v1 form staging with two explicitly directed writable DataTable
//! destinations. This is authoring validation, never a report of table rows.

use super::{
    check_draft, issue, stage_predicate_parts, validate_authoring_fields, FormProofPin, Issue,
    PredicateAction, PredicateColumnClause, PredicateFeedback,
};
use crate::workflow::column_identity::{
    metadata_reference::MetadataReference, AuthenticatedSchema,
};
use crate::{Bindings, Id, Input, WorkflowDocument};
use lensweft_catalog::Field;

/// An inert candidate. The host still owns the form visit and exact slot.
pub struct PreparedValidateForm {
    source: Id,
    proof_pin: FormProofPin,
    bindings: Bindings,
}

/// A read-only view scoped to the fresh native proof. It cannot authorize an
/// insertion, report error rows, or provide an issuer to another consumer.
pub struct ReviewedValidateForm<'view, 'live> {
    bindings: &'view Bindings,
    _proof: &'view AuthenticatedSchema<'live>,
}

impl ReviewedValidateForm<'_, '_> {
    pub fn bindings(&self) -> &Bindings {
        self.bindings
    }
}

impl PreparedValidateForm {
    /// Exact Input DataTable to use when reborrowing in the current visit.
    pub fn source(&self) -> &Id {
        &self.source
    }

    /// Reuse the proof/revision check already used for Filter. This does not
    /// renew the form's proof pin or its native visit.
    pub fn review<'view, 'live>(
        &'view self,
        document: &WorkflowDocument,
        proof: Option<&'view AuthenticatedSchema<'live>>,
    ) -> Result<ReviewedValidateForm<'view, 'live>, PredicateFeedback> {
        let fields = validate_authoring_fields().ok_or_else(|| issue(Issue::Descriptor, None))?;
        let current = self.proof_pin.review(
            PredicateAction::Validate,
            &fields,
            &self.bindings,
            document,
            proof,
        )?;
        Ok(ReviewedValidateForm {
            bindings: &self.bindings,
            _proof: current,
        })
    }
}

/// Prepare an exact Validate v1 candidate from canonical rows and stable
/// declarations. The two outputs are ordered [valid, errors]; both must be
/// writable, distinct, and already declared. No table values are read.
pub fn prepare_validate_form(
    supplied: [&Field; 4],
    document: &WorkflowDocument,
    source: &Id,
    destinations: [&Id; 2],
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<PreparedValidateForm, PredicateFeedback> {
    let canonical = validate_authoring_fields().ok_or_else(|| issue(Issue::Descriptor, None))?;
    if !canonical
        .iter()
        .zip(supplied)
        .all(|(&field, supplied)| std::ptr::eq(field, supplied))
    {
        return Err(issue(Issue::Descriptor, None).into());
    }
    let [table, schema, valid, errors] = canonical;
    let (_, literal) = stage_predicate_parts(document, source, reference, proof, clauses)?;
    let [valid_table, errors_table] = destinations;
    let bindings = Bindings {
        inputs: [
            (table.key.into(), Input::Variable(source.clone())),
            (schema.key.into(), Input::Json(literal)),
        ]
        .into(),
        outputs: [
            (valid.key.into(), valid_table.clone()),
            (errors.key.into(), errors_table.clone()),
        ]
        .into(),
    };
    check_draft(PredicateAction::Validate, &bindings, document)?;
    Ok(PreparedValidateForm {
        source: source.clone(),
        proof_pin: FormProofPin::new(document, reference),
        bindings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{
        column_identity::authoring_provider::{ColumnChange, ColumnSpec, SchemaChange},
        predicate::{PredicateAdvice, PredicateOperator},
        WorkflowDraft,
    };
    use crate::{Action, EditorSession, Scalar, Scope, Variable};
    use std::rc::Rc;

    #[test]
    fn validate_form_preserves_both_destinations_and_refuses_a_revoked_or_changed_schema() {
        let id = |name| Id::new(name).unwrap();
        let source = id("source");
        let valid = id("valid");
        let errors = id("errors");
        let document = WorkflowDocument::with_variables(
            id("validate_form"),
            3,
            vec![],
            [
                (&source, Scope::Input),
                (&valid, Scope::Output),
                (&errors, Scope::Local),
            ]
            .into_iter()
            .map(|(id, scope)| Variable {
                id: id.clone(),
                name: "Identical table label".into(),
                ty: Scalar::DataTable,
                scope,
            })
            .collect(),
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Validate", EditorSession::new(document));
        let session = Rc::new(());
        let request = draft
            .stage_native_sort_define(
                &session,
                &source,
                vec![ColumnSpec {
                    caption: "Label".into(),
                    kind: Scalar::Text,
                    nullable: false,
                    available: true,
                }],
            )
            .unwrap();
        let (mut issuer, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let document = draft.editor().document();
        let baseline = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        // Test the existing real lower publisher; no production Validate
        // authority is borrowed from a Sort form.
        let visit = issuer.begin_sort_visit(document, &session).unwrap();
        let lease = issuer
            .sort_lease(document, &session, &visit, &source)
            .unwrap();
        let fields = validate_authoring_fields().unwrap();
        let candidate = {
            let proof = issuer
                .authenticated_schema(document, &session, &visit, &source, &lease)
                .unwrap();
            let reference = MetadataReference::from_live(&proof).unwrap();
            let choices = proof.text_column_choices().unwrap();
            let [column] = choices.as_slice() else {
                panic!("one authenticated choice");
            };
            let clauses = [PredicateColumnClause {
                column: column.reference(),
                operator: PredicateOperator::StartsWith,
                text: "  é\t",
            }];
            let prepare = |requested, destinations| {
                prepare_validate_form(
                    requested,
                    document,
                    &source,
                    destinations,
                    &reference,
                    Some(&proof),
                    &clauses,
                )
            };
            assert_eq!(
                prepare(
                    [fields[0], fields[1], fields[3], fields[2]],
                    [&valid, &errors]
                )
                .err()
                .unwrap()
                .advice,
                PredicateAdvice::UnsupportedAction,
            );
            assert_eq!(
                prepare(fields, [&valid, &valid]).err().unwrap().advice,
                PredicateAdvice::ChooseDistinctOutputs,
            );
            assert_eq!(
                prepare(fields, [&valid, &source]).err().unwrap().advice,
                PredicateAdvice::ChooseWritableTable,
            );
            prepare(fields, [&valid, &errors]).unwrap()
        };

        assert_eq!(candidate.source(), &source);
        // Use a new borrow of the same actual visit and unchanged schema.
        {
            let current = issuer
                .authenticated_schema(document, &session, &visit, &source, &lease)
                .unwrap();
            let viewed = candidate.review(document, Some(&current)).unwrap();
            let bindings = viewed.bindings();
            assert_eq!(bindings.outputs.get("valid"), Some(&valid));
            assert_eq!(bindings.outputs.get("errors"), Some(&errors));
            assert_eq!(
                bindings.inputs.get("table"),
                Some(&Input::Variable(source.clone())),
            );
            let Some(Input::Json(schema)) = bindings.inputs.get("schema") else {
                panic!("exact directed JSON schema");
            };
            assert_eq!(schema.as_value()["all"][0]["op"], "starts_with");
            assert_eq!(schema.as_value()["all"][0]["text"], "  é\t");
            assert!(Action::catalog("data.validate", 1, bindings.clone()).is_err());
        }
        assert!(issuer.revoke_sort_visit(&visit));
        assert!(issuer
            .authenticated_schema(document, &session, &visit, &source, &lease)
            .is_err());
        assert_eq!(
            candidate.review(document, None).err().unwrap().advice,
            PredicateAdvice::SourceUnavailable,
        );

        let (expected, column_id, mut spec) = {
            let schema = issuer.schema(document, &session, &source).unwrap();
            let column = &schema.columns()[0];
            (
                schema.revision().clone(),
                column.id().clone(),
                column.spec().clone(),
            )
        };
        spec.caption = "Same ID; revised caption".into();
        issuer
            .change_schema(
                document,
                &session,
                &source,
                SchemaChange::Replace {
                    expected,
                    columns: vec![ColumnChange::Keep {
                        id: column_id,
                        spec,
                    }],
                },
            )
            .unwrap();
        let visit = issuer.begin_sort_visit(document, &session).unwrap();
        let lease = issuer
            .sort_lease(document, &session, &visit, &source)
            .unwrap();
        let refreshed = issuer
            .authenticated_schema(document, &session, &visit, &source, &lease)
            .unwrap();
        assert_eq!(
            candidate
                .review(document, Some(&refreshed))
                .err()
                .unwrap()
                .advice,
            PredicateAdvice::SourceUnavailable,
        );
        assert_eq!(draft.to_bytes().unwrap(), baseline);
        assert_eq!(draft.editor().history_state(), history);
    }
}
