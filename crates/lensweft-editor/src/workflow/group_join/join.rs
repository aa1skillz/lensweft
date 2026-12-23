//! Closed Join v1 authoring options. No matching, source row access or CSV.
use lensweft_catalog::{Field, FieldType, Role};

use super::super::column_identity::{
    encode_with_names, verify_distinct_writable_tables, verify_ordered_text_keys,
    AuthenticatedSchema, ColumnRef, TextColumnChoice,
};
use super::syntax;
use super::{DraftIssue, RemainingProof};
use crate::{Id, WorkflowDocument};

pub(in crate::workflow) const ID: &str = "data.join";
pub(in crate::workflow) const MODE: &str = "inner";
pub(in crate::workflow) const CARDINALITY: &str = "one_to_one";

pub fn join_v1_fields() -> Option<[&'static Field; 7]> {
    syntax::directed_v1(
        ID,
        [
            ("left", Role::Input, FieldType::DataTable),
            ("right", Role::Input, FieldType::DataTable),
            ("keys", Role::Input, FieldType::List),
            ("mode", Role::Input, FieldType::Text),
            ("cardinality", Role::Input, FieldType::Text),
            ("table", Role::Output, FieldType::DataTable),
            ("unmatched", Role::Output, FieldType::DataTable),
        ],
    )
}

/// Each pair occupies the same ordered ordinal on both authenticated sides.
pub struct JoinOptions {
    left: Vec<ColumnRef>,
    right: Vec<ColumnRef>,
}

impl JoinOptions {
    pub fn paired_keys(&self) -> impl ExactSizeIterator<Item = (&ColumnRef, &ColumnRef)> {
        self.left.iter().zip(&self.right)
    }
}

pub fn parse_join_options(
    keys: &str,
    mode: &str,
    cardinality: &str,
) -> Result<JoinOptions, DraftIssue> {
    let keys = syntax::literal_binding(keys)?;
    let mode = syntax::literal_binding(mode)?;
    let cardinality = syntax::literal_binding(cardinality)?;
    if syntax::body(&mode, "Text")?.as_str() != Some(MODE) {
        return Err(DraftIssue::Mode);
    }
    if syntax::body(&cardinality, "Text")?.as_str() != Some(CARDINALITY) {
        return Err(DraftIssue::Cardinality);
    }
    let mut left = Vec::new();
    let mut right = Vec::new();
    for pair in syntax::list(&keys)? {
        let fields = syntax::typed(pair, "Record")
            .and_then(|record| syntax::closed(record, &["left", "right"]))
            .ok_or(DraftIssue::Shape)?;
        let a = syntax::column(&fields["left"])?;
        let b = syntax::column(&fields["right"])?;
        syntax::push_unique_column(&mut left, a)?;
        syntax::push_unique_column(&mut right, b)?;
    }
    Ok(JoinOptions { left, right })
}

/// Existing declarations and explicitly paired choices, in requested order.
pub struct JoinLiteralRequest<'a> {
    pub sources: [&'a Id; 2],
    pub destinations: [&'a Id; 2],
    pub current: [&'a AuthenticatedSchema<'a>; 2],
    pub pairs: &'a [(&'a TextColumnChoice<'a>, &'a TextColumnChoice<'a>)],
}

/// Stage ordered pairs chosen from canonical live proofs. The result is an
/// editable claim, not an output plan, a persistable action, or row proof.
/// Both sides are rechecked; captions and positional choices grant nothing.
pub fn stage_join_choices(
    workflow: &WorkflowDocument,
    supplied: [&Field; 7],
    request: JoinLiteralRequest<'_>,
) -> Result<JoinOptions, DraftIssue> {
    prepare_join_refs(
        workflow,
        supplied,
        request.sources,
        request.destinations,
        request.current,
        request
            .pairs
            .iter()
            .map(|(left, right)| (left.reference(), right.reference())),
    )
}

/// The native form retains stable issued refs across painting, not live proof
/// borrows. Reauthenticate every choice with the current dual-source proof.
pub(in crate::workflow) fn prepare_join_refs<'live, 'keys>(
    workflow: &WorkflowDocument,
    supplied: [&Field; 7],
    sources: [&'live Id; 2],
    destinations: [&'live Id; 2],
    current: [&'live AuthenticatedSchema<'live>; 2],
    pairs: impl ExactSizeIterator<Item = (&'keys ColumnRef, &'keys ColumnRef)>,
) -> Result<JoinOptions, DraftIssue> {
    syntax::require_key_count(pairs.len())?;
    let mut options = JoinOptions {
        left: Vec::with_capacity(pairs.len()),
        right: Vec::with_capacity(pairs.len()),
    };
    let (left, right): (Vec<_>, Vec<_>) = pairs.unzip();
    for (left, right) in current[0]
        .with_names(left)
        .into_iter()
        .zip(current[1].with_names(right))
    {
        syntax::push_unique_column(&mut options.left, left)?;
        syntax::push_unique_column(&mut options.right, right)?;
    }
    let _remaining = verify_join_draft(
        workflow,
        supplied,
        JoinDraft {
            sources,
            destinations,
            current: current.map(Some),
            options: &options,
        },
    )?;
    // Keep the same bounded tagged wire even for non-persistable staging.
    // Do not publish an encoded Join while complete output proof is absent.
    encode_join_options(&options)?.options()
}

/// Canonical configuration bytes only: these do not assert either source
/// snapshot, prove output identities or admit a Join by themselves.
pub(in crate::workflow) struct JoinDraftLiterals {
    keys: String,
    mode: String,
    cardinality: String,
}

impl JoinDraftLiterals {
    pub(in crate::workflow) fn options(&self) -> Result<JoinOptions, DraftIssue> {
        parse_join_options(&self.keys, &self.mode, &self.cardinality)
    }

    pub(in crate::workflow) fn binding_payloads(
        &self,
    ) -> Result<(crate::workflow::JsonLiteral, String, String), DraftIssue> {
        self.options()?;
        let keys = syntax::literal_binding(&self.keys)?;
        let values = syntax::body(&keys, "List")?.clone();
        let list =
            crate::workflow::JsonLiteral::from_projected(values).map_err(|_| DraftIssue::Shape)?;
        Ok((list, MODE.to_owned(), CARDINALITY.to_owned()))
    }
}

pub(in crate::workflow) fn encode_join_options(
    options: &JoinOptions,
) -> Result<JoinDraftLiterals, DraftIssue> {
    // Both sides share one budget.
    let columns = [options.left.as_slice(), &options.right].concat();
    let keys = encode_with_names(&columns, |columns| {
        let (left, right) = columns.split_at(options.left.len());
        let pairs = left.iter().zip(right).map(|(left, right)| {
            serde_json::json!({
                "type": "Record",
                "value": {"left": left.tagged_record(), "right": right.tagged_record()},
            })
        });
        syntax::encode_literal("List", serde_json::Value::Array(pairs.collect()))
    })?;
    let mode = syntax::encode_literal("Text", serde_json::json!(MODE))?;
    let cardinality = syntax::encode_literal("Text", serde_json::json!(CARDINALITY))?;
    let literals = JoinDraftLiterals {
        keys,
        mode,
        cardinality,
    };
    literals.options()?;
    Ok(literals)
}

pub struct JoinDraft<'a, 'options> {
    pub sources: [&'a Id; 2],
    pub destinations: [&'a Id; 2],
    pub current: [Option<&'a AuthenticatedSchema<'a>>; 2],
    pub options: &'options JoinOptions,
}

/// Authenticate each selected column against its own source and check two
/// distinct existing destinations. Do not treat input proof as output shape:
/// names/order and provider RowIds for diagnostics are still required.
pub fn verify_join_draft(
    workflow: &WorkflowDocument,
    supplied: [&Field; 7],
    draft: JoinDraft<'_, '_>,
) -> Result<RemainingProof, DraftIssue> {
    let canonical = join_v1_fields().ok_or(DraftIssue::DirectedFields)?;
    syntax::require_exact_rows(supplied, canonical)?;
    let [left, right] = draft.sources;
    if left == right {
        return Err(DraftIssue::SameSource);
    }
    let [table, unmatched] = draft.destinations;
    verify_distinct_writable_tables(workflow, table, unmatched).map_err(DraftIssue::Provider)?;
    verify_ordered_text_keys(workflow, left, draft.current[0], &draft.options.left)
        .map_err(DraftIssue::Provider)?;
    verify_ordered_text_keys(workflow, right, draft.current[1], &draft.options.right)
        .map_err(DraftIssue::Provider)?;
    // An authenticated visible conflict is conclusive; its absence is not.
    // Hidden/missing columns and provider row snapshots still require proof.
    if let Some((left, right)) = draft.current[0]
        .and_then(AuthenticatedSchema::available_column_captions)
        .zip(draft.current[1].and_then(AuthenticatedSchema::available_column_captions))
    {
        reject_visible_projection_conflicts(left, right, &draft.options.right)?;
    }
    Ok(RemainingProof::OutputColumnsAndRowSnapshot)
}

// Both iterators are only the *visible* projection of already verified source
// metadata. Never treat their contents or length as complete output proof.
fn reject_visible_projection_conflicts<'a>(
    left: impl Iterator<Item = (&'a str, &'a str)>,
    right: impl Iterator<Item = (&'a str, &'a str)>,
    right_keys: &[ColumnRef],
) -> Result<(), DraftIssue> {
    let projected = left.chain(right.filter(|(column_id, _)| {
        !right_keys
            .iter()
            .any(|key| key.matches_column_id(column_id))
    }));
    let mut captions = std::collections::HashSet::new();
    for (_, caption) in projected {
        if !syntax::exact_label_token(caption) {
            return Err(DraftIssue::MissingOutputMetadata);
        }
        if !captions.insert(caption) {
            return Err(DraftIssue::OutputColumnCollision);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::syntax::fixture::{col, document, id, literal};
    use super::*;
    use crate::workflow::column_identity::ColumnIdentityError;
    use lensweft_catalog::Availability;
    use serde_json::{json, Value};

    fn pair(left: &str, right: &str) -> Value {
        json!({"type":"Record","value":{
            "left":col("left_in", left), "right":col("right_in",right)
        }})
    }

    fn opts() -> (String, String, String) {
        (
            literal("List", json!([pair("b", "a"), pair("a", "b")])),
            literal("Text", json!("inner")),
            literal("Text", json!("one_to_one")),
        )
    }

    #[test]
    fn preserves_pair_order_and_exact_approved_literals() {
        let (keys, mode, cardinality) = opts();
        let parsed = parse_join_options(&keys, &mode, &cardinality).unwrap();
        let one = parse_join_options(
            &literal("List", json!([pair("b", "a")])),
            &mode,
            &cardinality,
        )
        .unwrap();
        assert_eq!(parsed.paired_keys().len(), 2);
        assert!(parsed.paired_keys().next() == one.paired_keys().next());
        let fields = join_v1_fields().unwrap();
        assert_eq!(fields[5].key, "table");
        assert_eq!(fields[6].key, "unmatched");
        assert_eq!(
            lensweft_catalog::availability(ID, Some(1)),
            Availability::Unsupported
        );
    }

    /// The pairs that fit without names fit whatever the columns are called. Both sides lose their names together.
    #[test]
    fn names_never_lower_how_many_pairs_a_join_can_use() {
        let options = |count: u8, name: &str| {
            let side = |table: &str| {
                (0..count)
                    .map(|serial| {
                        ColumnRef::new(
                            id(table),
                            "session_1".into(),
                            "schema_session_1_0000000000000001".into(),
                            "revision_session_1_0000000000000002".into(),
                            format!("column_session_1_{serial:016x}{name}"),
                        )
                        .unwrap()
                    })
                    .collect()
            };
            JoinOptions {
                left: side("left_in"),
                right: side("right_in"),
            }
        };
        let name = format!(":{}", "\"".repeat(80));
        let (mut most, mut kept) = ([0; 2], true);
        for count in 1..=8 {
            for (most, name) in most.iter_mut().zip(["", name.as_str()]) {
                let Ok(literals) = encode_join_options(&options(count, name)) else {
                    continue;
                };
                *most = count;
                let read = literals.options().unwrap();
                let names: Vec<_> = read
                    .paired_keys()
                    .flat_map(|(a, b)| [a.saved_name(), b.saved_name()])
                    .collect();
                assert!(names.iter().all(|name| *name == names[0]), "{names:?}");
                kept = names[0].is_some();
                assert!(count > 1 || kept != name.is_empty());
            }
        }
        assert!(!kept, "the largest step has no room for names");
        assert!((4..8).contains(&most[0]), "{most:?}");
        assert_eq!(most[0], most[1]);
    }

    #[test]
    fn rejects_extra_and_repeated_side_columns_and_wrong_mode() {
        let (keys, mode, cardinality) = opts();
        let parse = |k: &str, m: &str, c: &str| parse_join_options(k, m, c).err();
        assert_eq!(
            parse(&keys, &literal("Text", json!("Inner")), &cardinality),
            Some(DraftIssue::Mode)
        );
        assert_eq!(
            parse(&keys, &mode, &literal("Text", json!("one_to_many"))),
            Some(DraftIssue::Cardinality)
        );
        assert_eq!(
            parse(&keys, r#"{"kind":"variable","id":"left_in"}"#, &cardinality),
            Some(DraftIssue::Shape)
        );
        assert_eq!(
            parse(
                &literal("List", json!([pair("a", "b"), pair("a", "c")])),
                &mode,
                &cardinality
            ),
            Some(DraftIssue::DuplicateKey)
        );
        assert_eq!(
            parse(
                &literal("List", json!([pair("a", "b"), pair("c", "b")])),
                &mode,
                &cardinality
            ),
            Some(DraftIssue::DuplicateKey)
        );
        let mut unknown = pair("a", "b");
        unknown["value"]["suffix"] = json!("forbidden");
        assert_eq!(
            parse(&literal("List", json!([unknown])), &mode, &cardinality),
            Some(DraftIssue::Shape)
        );
        let mut other = pair("a", "b");
        other["value"]["left"]["value"]["table_id"]["value"] = json!("right_in");
        assert_eq!(
            parse(
                &literal("List", json!([pair("b", "a"), other])),
                &mode,
                &cardinality
            ),
            Some(DraftIssue::MixedSnapshot)
        );
    }

    #[test]
    fn no_input_proof_or_distinct_destinations_never_publish() {
        let workflow = document();
        let (keys, mode, cardinality) = opts();
        let options = parse_join_options(&keys, &mode, &cardinality).unwrap();
        let fields = join_v1_fields().unwrap();
        let a = id("left_in");
        let b = id("right_in");
        let matched = id("matched");
        let unmatched = id("diagnostic");
        let check = |f, s, d| {
            verify_join_draft(
                &workflow,
                f,
                JoinDraft {
                    sources: s,
                    destinations: d,
                    current: [None, None],
                    options: &options,
                },
            )
        };
        assert_eq!(
            check(fields, [&a, &b], [&matched, &unmatched]),
            Err(DraftIssue::Provider(
                ColumnIdentityError::ProviderUnavailable
            ))
        );
        assert_eq!(
            check(fields, [&a, &a], [&matched, &unmatched]),
            Err(DraftIssue::SameSource)
        );
        assert_eq!(
            check(fields, [&a, &b], [&matched, &matched]),
            Err(DraftIssue::Provider(
                ColumnIdentityError::DestinationCollision
            ))
        );
        let mut swapped = fields;
        swapped.swap(5, 6);
        assert_eq!(
            check(swapped, [&a, &b], [&matched, &unmatched]),
            Err(DraftIssue::DirectedFields)
        );
        assert_eq!(workflow.revision(), 9);
        assert!(workflow.body().is_empty());
    }

    #[test]
    fn projected_visible_join_conflicts_are_refused_without_proving_completeness() {
        let (keys, mode, cardinality) = opts();
        let options = parse_join_options(&keys, &mode, &cardinality).unwrap();
        let left = [("left-key", "Key"), ("left-detail", "Detail")];

        // The exact right key IDs, not captions or positions, are omitted.
        // Preserve spelling/spacing; never silently normalize or suffix.
        let right = [("right-detail", "Detail "), ("a", "Key"), ("b", "Detail")];
        assert_eq!(
            reject_visible_projection_conflicts(
                left.into_iter(),
                right.into_iter(),
                &options.right
            ),
            Ok(()),
        );
        assert_eq!(
            reject_visible_projection_conflicts(
                left.into_iter(),
                [("a", "Key"), ("not-a-key", "Key")].into_iter(),
                &options.right,
            ),
            Err(DraftIssue::OutputColumnCollision),
        );
        assert_eq!(
            reject_visible_projection_conflicts(
                [("l1", "Detail"), ("l2", "Detail")].into_iter(),
                right.into_iter(),
                &options.right,
            ),
            Err(DraftIssue::OutputColumnCollision),
        );
        assert_eq!(
            reject_visible_projection_conflicts(
                left.into_iter(),
                [("not-a-key", "")].into_iter(),
                &options.right,
            ),
            Err(DraftIssue::MissingOutputMetadata),
        );
        // This tests only the projection rule: no synthetic schema/grant is
        // constructed and a nonconflicting visible projection is not ready.
    }

    #[test]
    fn current_single_table_visit_cannot_supply_second_join_side() {
        use crate::workflow::column_identity::authoring_provider::{ColumnSpec, MetadataError};
        use crate::workflow::WorkflowDraft;
        use crate::{EditorSession, Scalar};
        use std::rc::Rc;

        let mut draft = WorkflowDraft::new("Join authoring only", EditorSession::new(document()));
        let before = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let left = id("left_in");
        let right = id("right_in");
        let matched = id("matched");
        let unmatched = id("diagnostic");
        let session = Rc::new(());
        let columns = vec![ColumnSpec {
            caption: "Key".into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        }];
        let request = draft
            .stage_native_sort_define(&session, &left, columns.clone())
            .unwrap();
        let (mut attachment, _) = draft.apply_native_sort_define(&session, request).unwrap();
        assert_eq!(
            draft
                .stage_native_sort_define(&session, &right, columns)
                .err(),
            Some(MetadataError::SchemaAlreadyRegistered)
        );
        let workflow = draft.editor().document();
        let visit = attachment.begin_sort_visit(workflow, &session).unwrap();
        let lease = attachment
            .sort_lease(workflow, &session, &visit, &left)
            .unwrap();
        assert_eq!(
            attachment
                .sort_lease(workflow, &session, &visit, &right)
                .err(),
            Some(MetadataError::InvalidTable)
        );
        let proof = attachment
            .authenticated_schema(workflow, &session, &visit, &left, &lease)
            .unwrap();
        let choices = proof.text_column_choices().unwrap();
        let left_choice = &choices[0];
        let fields = join_v1_fields().unwrap();
        let keys = literal(
            "List",
            json!([{
                "type": "Record",
                "value": {"left": left_choice.reference().tagged_record(), "right": col("right_in", "untrusted")}
            }]),
        );
        let (_, mode, cardinality) = opts();
        let options = parse_join_options(&keys, &mode, &cardinality).unwrap();
        let check = |current| {
            verify_join_draft(
                workflow,
                fields,
                JoinDraft {
                    sources: [&left, &right],
                    destinations: [&matched, &unmatched],
                    current,
                    options: &options,
                },
            )
        };
        assert_eq!(
            check([Some(&proof), None]),
            Err(DraftIssue::Provider(
                ColumnIdentityError::ProviderUnavailable
            ))
        );
        assert_eq!(
            check([Some(&proof), Some(&proof)]),
            Err(DraftIssue::Provider(ColumnIdentityError::StaleSchema))
        );
        assert_eq!(
            stage_join_choices(
                workflow,
                fields,
                JoinLiteralRequest {
                    sources: [&left, &right],
                    destinations: [&matched, &unmatched],
                    current: [&proof, &proof],
                    pairs: &[(left_choice, left_choice)],
                }
            )
            .err(),
            Some(DraftIssue::Provider(ColumnIdentityError::StaleSchema))
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
    }
}
