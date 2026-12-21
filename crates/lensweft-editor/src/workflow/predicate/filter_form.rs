//! Filter v1 form staging only. The native owner must borrow from its active
//! verified visit separately at Prepare and Review. Neither the form nor its
//! output grants authority, occupies an insertion slot, or mutates a draft.

use super::{
    check_draft, filter_authoring_fields, issue, stage_predicate_parts, FormProofPin, Issue,
    PredicateAction, PredicateColumnClause, PredicateFeedback,
};
use crate::workflow::column_identity::{
    metadata_reference::MetadataReference, AuthenticatedSchema,
};
use crate::{Bindings, Id, Input, WorkflowDocument};
use lensweft_catalog::Field;

/// An inert, directed form candidate. A schema reference pins provenance but
/// does not retain a proof, visit, issuer, or publisher.
pub struct PreparedFilterForm {
    source: Id,
    proof_pin: FormProofPin,
    bindings: Bindings,
}

/// A synchronous view for the native owner's final validation. This view may
/// not outlive the new proof. It is not an insertion or session receipt.
pub struct ReviewedFilterForm<'view, 'live> {
    bindings: &'view Bindings,
    _proof: &'view AuthenticatedSchema<'live>,
}

impl ReviewedFilterForm<'_, '_> {
    pub fn bindings(&self) -> &Bindings {
        self.bindings
    }
}

impl PreparedFilterForm {
    /// Use this exact declared Input ID when asking the active native owner to
    /// lend a new proof. The caller must still recheck its form visit and slot.
    pub fn source(&self) -> &Id {
        &self.source
    }

    /// Called by the active owner, not by saved JSON or generic Open. A fresh
    /// borrow cannot refresh the original schema revision or draft pin.
    pub fn review<'view, 'live>(
        &'view self,
        document: &WorkflowDocument,
        proof: Option<&'view AuthenticatedSchema<'live>>,
    ) -> Result<ReviewedFilterForm<'view, 'live>, PredicateFeedback> {
        let fields = filter_authoring_fields().ok_or_else(|| issue(Issue::Descriptor, None))?;
        let current = self.proof_pin.review(
            PredicateAction::Filter,
            &fields,
            &self.bindings,
            document,
            proof,
        )?;
        Ok(ReviewedFilterForm {
            bindings: &self.bindings,
            _proof: current,
        })
    }
}

/// Convert the native form's chosen stable ColumnRefs and one existing
/// writable destination into the exact directed Filter v1 configuration.
pub fn prepare_filter_form(
    supplied: [&Field; 3],
    document: &WorkflowDocument,
    source: &Id,
    destination: &Id,
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<PreparedFilterForm, PredicateFeedback> {
    let canonical = filter_authoring_fields().ok_or_else(|| issue(Issue::Descriptor, None))?;
    if !canonical
        .iter()
        .zip(supplied)
        .all(|(&field, supplied)| std::ptr::eq(field, supplied))
    {
        return Err(issue(Issue::Descriptor, None).into());
    }
    let [table, condition, output] = canonical;
    let (_, literal) = stage_predicate_parts(document, source, reference, proof, clauses)?;
    let bindings = Bindings {
        inputs: [
            (table.key.into(), Input::Variable(source.clone())),
            (condition.key.into(), Input::Json(literal)),
        ]
        .into(),
        outputs: [(output.key.into(), destination.clone())].into(),
    };
    check_draft(PredicateAction::Filter, &bindings, document)?;
    Ok(PreparedFilterForm {
        source: source.clone(),
        proof_pin: FormProofPin::new(document, reference),
        bindings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{
        column_identity::authoring_provider::ColumnSpec,
        predicate::{PredicateAdvice, PredicateOperator, FILTER_ID},
        WorkflowDraft,
    };
    use crate::{Action, EditorSession, Scalar, Scope, Variable};
    use std::rc::Rc;

    #[test]
    fn filter_form_carries_only_the_directed_candidate_between_live_borrows() {
        let id = |name| Id::new(name).unwrap();
        let input = id("source_table");
        let output = id("writable_table");
        let document = WorkflowDocument::with_variables(
            id("filter_form"),
            3,
            vec![],
            [(&input, Scope::Input), (&output, Scope::Output)]
                .into_iter()
                .map(|(id, scope)| Variable {
                    id: id.clone(),
                    name: "Same table label".into(),
                    ty: Scalar::DataTable,
                    scope,
                })
                .collect(),
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Filter form", EditorSession::new(document));
        let session = Rc::new(());
        let request = draft
            .stage_native_sort_define(
                &session,
                &input,
                vec![
                    ColumnSpec {
                        caption: "Same column label".into(),
                        kind: Scalar::Text,
                        nullable: false,
                        available: true,
                    };
                    2
                ],
            )
            .unwrap();
        let (mut authority, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let document = draft.editor().document();
        let wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let fields = filter_authoring_fields().unwrap();
        // Exercise the only installed real fixture lender on this Editor pin.
        // Production Filter must have its own active native visit contract.
        let visit = authority.begin_sort_visit(document, &session).unwrap();
        let lease = authority
            .sort_lease(document, &session, &visit, &input)
            .unwrap();
        let (candidate, chosen) = {
            let proof = authority
                .authenticated_schema(document, &session, &visit, &input, &lease)
                .unwrap();
            let reference = MetadataReference::from_live(&proof).unwrap();
            let choices = proof.text_column_choices().unwrap();
            let [first, second] = choices.as_slice() else {
                panic!("two owner-issued choices")
            };
            assert_eq!(first.caption(), second.caption());
            assert_ne!(first.reference(), second.reference());
            let clauses = [PredicateColumnClause {
                column: second.reference(),
                operator: PredicateOperator::Eq,
                text: "  Å  ",
            }];
            assert_eq!(
                prepare_filter_form(
                    [fields[2], fields[1], fields[0]],
                    document,
                    &input,
                    &output,
                    &reference,
                    Some(&proof),
                    &clauses,
                )
                .err()
                .unwrap()
                .advice,
                PredicateAdvice::UnsupportedAction,
            );
            assert_eq!(
                prepare_filter_form(
                    fields,
                    document,
                    &input,
                    &input,
                    &reference,
                    Some(&proof),
                    &clauses
                )
                .err()
                .unwrap()
                .advice,
                PredicateAdvice::ChooseWritableTable,
            );
            (
                prepare_filter_form(
                    fields,
                    document,
                    &input,
                    &output,
                    &reference,
                    Some(&proof),
                    &clauses,
                )
                .unwrap(),
                second.reference().clone(),
            )
        };
        assert_eq!(candidate.source(), &input);
        assert!(authority.revoke_sort_visit(&visit));
        assert!(authority
            .authenticated_schema(document, &session, &visit, &input, &lease)
            .is_err());
        assert_eq!(
            candidate.review(document, None).err().unwrap().advice,
            PredicateAdvice::SourceUnavailable
        );
        let visit = authority.begin_sort_visit(document, &session).unwrap();
        let lease = authority
            .sort_lease(document, &session, &visit, &input)
            .unwrap();
        let current = authority
            .authenticated_schema(document, &session, &visit, &input, &lease)
            .unwrap();
        let revised = WorkflowDocument::with_variables(
            document.id().clone(),
            document.revision() + 1,
            vec![],
            document.variables().to_vec(),
        )
        .unwrap();
        assert_eq!(
            candidate
                .review(&revised, Some(&current))
                .err()
                .unwrap()
                .advice,
            PredicateAdvice::SourceUnavailable,
        );
        let review = candidate.review(document, Some(&current)).unwrap();
        let bindings = review.bindings();
        assert_eq!(
            bindings.inputs.get("table"),
            Some(&Input::Variable(input.clone()))
        );
        assert_eq!(bindings.outputs.get("table"), Some(&output));
        let Some(Input::Json(condition)) = bindings.inputs.get("condition") else {
            panic!("exact typed condition");
        };
        assert_eq!(condition.as_value()["all"][0]["text"], "  Å  ");
        assert!(chosen.matches_column_id(
            condition.as_value()["all"][0]["column"]["column_id"]
                .as_str()
                .unwrap()
        ));
        // Review alone never authorizes generic construction or persistence.
        assert!(Action::catalog(FILTER_ID, 1, bindings.clone()).is_err());
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    }
}
